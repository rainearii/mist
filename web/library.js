// The page side of crates/mud-client/src/web.rs, linked into mist-client.js.
// It runs in a worker, so a slow script never stops the page.
addToLibrary({
    $Mist: {
        sockets: new Map(),
        bytes: (ptr, len) => HEAPU8.slice(ptr, ptr + len),
        text: (ptr, len) => new TextDecoder().decode(HEAPU8.subarray(ptr, ptr + len)),
        // Rust takes the buffer back. Allocating can move the memory, so HEAPU8 is read afterwards.
        give: (data) => {
            const ptr = Mist.alloc(data.length);
            HEAPU8.set(data, ptr);
            return [ptr, data.length];
        },
        request: ({ id, method, path, headers, body }) => {
            headers = headers.filter(([name]) => !["authorization", "host", "origin"].includes(name.toLowerCase()));
            headers.push(["authorization", Mist.authorization], ["host", Mist.host]);
            if (body)
                headers.push(["content-length", String(body.byteLength)]);
            const head = new TextEncoder().encode(JSON.stringify({ method, path, headers }));
            Mist.start(id, ...Mist.give(head), ...Mist.give(new Uint8Array(body ?? 0)));
            Mist.pump();
        },
        // A login ticket goes to the gateway only: Rust and Lua never see it.
        passkey: (login) => {
            const socket = [...Mist.sockets.values()].find(({ readyState }) => readyState === WebSocket.OPEN);
            if (socket)
                socket.send(JSON.stringify(login));
            else
                postMessage({ passkey: "early" });
        },
        event: (id, kind, data) => {
            // Closed by the client: nothing in Rust waits for it any more.
            if (!Mist.sockets.has(id))
                return;
            if (kind === 2)
                Mist.sockets.delete(id);
            Mist.socket(id, kind, ...Mist.give(data ?? new Uint8Array()));
            Mist.pump();
        },
    },
    mist_init__deps: ["$Mist", "$wasmTable"],
    mist_init: (pump, alloc, request, socket) => {
        Mist.pump = wasmTable.get(pump);
        Mist.alloc = wasmTable.get(alloc);
        Mist.start = wasmTable.get(request);
        Mist.socket = wasmTable.get(socket);
        // Game timers and delays. Everything else pumps as it arrives.
        setInterval(Mist.pump, 15);
        onmessage = ({ data }) => {
            // worker.js answers a flush.
            if (data.passkey)
                Mist.passkey(data.passkey);
            else if (!data.flush)
                Mist.request(data);
        };
    },
    mist_ready__deps: ["$Mist"],
    mist_ready: (ptr, len) => {
        const url = new URL(Mist.text(ptr, len));
        Mist.host = url.host;
        Mist.authorization = "Bearer " + url.hash.slice(1);
        postMessage({ ready: true });
    },
    mist_respond__deps: ["$Mist"],
    mist_respond: (id, status, headers, headersLen, body, bodyLen) => {
        const data = Mist.bytes(body, bodyLen).buffer;
        postMessage({ id, status, headers: JSON.parse(Mist.text(headers, headersLen)), body: data }, [data]);
    },
    mist_login__deps: ["$Mist"],
    mist_login: (ptr, len) => postMessage({ login: Mist.text(ptr, len) }),
    mist_exit__deps: ["$Mist"],
    mist_exit: (ptr, len) => postMessage({ exit: Mist.text(ptr, len) }),
    mist_socket_open__deps: ["$Mist"],
    mist_socket_open: (id, host, len, port) => {
        const url = new URL(Module["gateway"]);
        url.searchParams.set("host", Mist.text(host, len));
        url.searchParams.set("port", port);
        const socket = new WebSocket(url);
        socket.binaryType = "arraybuffer";
        socket.onopen = () => Mist.event(id, 0);
        socket.onmessage = ({ data }) => typeof data === "string"
            ? postMessage({ passkey: data })
            : Mist.event(id, 1, new Uint8Array(data));
        socket.onclose = ({ reason }) => Mist.event(id, 2, new TextEncoder().encode(reason));
        Mist.sockets.set(id, socket);
    },
    // The gateway makes the connection to the game, so only the site's list of games knows this.
    mist_encrypted__deps: ["$Mist"],
    mist_encrypted: (host, len, port) => Module["encrypted"].includes(`${Mist.text(host, len)}:${port}`.toLowerCase()),
    mist_socket_send__deps: ["$Mist"],
    mist_socket_send: (id, data, len) => Mist.sockets.get(id)?.send(Mist.bytes(data, len)),
    mist_socket_close__deps: ["$Mist"],
    mist_socket_close: (id) => {
        const socket = Mist.sockets.get(id);
        Mist.sockets.delete(id);
        socket?.close();
    },
});
