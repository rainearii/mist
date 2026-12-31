"use strict";
// What a screen reader is told of the game, and the keys of screen reader mode.
// Text goes to two live regions. Only the player's own choice turns the mode on:
// a page cannot tell whether a screen reader runs, and the game is not told.
var Speak;
(function (Speak) {
    Speak.defaults = { mode: null, speak: "all", prompts: "changed", decoration: false, own: false, focused: false };
    const t = MenuLanguage.text;
    const polite = document.getElementById("announcements");
    const assertive = document.getElementById("urgent-announcements");
    const button = (id) => document.getElementById(id);
    const modeButton = button("reader-mode"), placeButton = button("reader-place");
    const statusButton = button("reader-status"), quietButton = button("reader-quiet");
    let settings = Speak.defaults;
    let enabled = true;
    let quiet = false;
    Speak.on = () => settings.mode === true;
    // One element for each message. Replacing the last ones would lose what is not read yet.
    let sweeper = 0;
    function put(text, now = false) {
        const node = document.createElement("div");
        node.textContent = text;
        const region = now ? assertive : polite;
        region.append(node);
        while (region.childElementCount > 300)
            region.firstChild.remove();
        clearTimeout(sweeper);
        sweeper = window.setTimeout(() => { polite.replaceChildren(); assertive.replaceChildren(); }, 10000);
    }
    const fill = (english, values) => t(english).replace(/\{(\w+)\}/g, (_, name) => String(values[name]));
    /** A message of Mist itself. */
    function tell(text, now = false) { if (enabled)
        put(text.replace(/M\*st/g, "Mist"), now); }
    Speak.tell = tell;
    // The last lines, for Alt+1 to Alt+0. Newest last.
    const recent = [];
    let unread = 0;
    function remember(text) {
        recent.push(text);
        if (recent.length > 10)
            recent.shift();
    }
    function read(text) {
        remember(text);
        if (!enabled || quiet)
            return;
        if (Speak.on() && settings.focused && !document.hasFocus())
            unread++;
        else
            put(text);
    }
    window.addEventListener("focus", () => {
        if (unread)
            tell(fill(unread === 1 ? "1 new line" : "{n} new lines", { n: unread }));
        unread = 0;
    });
    const asks = (text) => /[?:]$/.test(text.trim());
    const content = /[\p{L}\p{N}\p{Extended_Pictographic}]/u;
    /** The text without rules, frames and drawings. Empty if nothing else is in it. */
    function plain(text) {
        const rest = text.replace(/[\u2500-\u259f\u2800-\u28ff]+/g, " ")
            .replace(/([^\p{L}\p{N}\s])\1{2,}/gu, " ").replace(/[-=~*_#+|\\/<>^`'.:]{4,}/g, " ")
            .replace(/\s+/g, " ").trim();
        if (!content.test(rest))
            return "";
        // A drawing: many signs, no number, no word.
        const signs = rest.replace(/\s/g, ""), letters = signs.match(/\p{L}/gu)?.length ?? 0;
        return signs.length >= 8 && letters * 2 < signs.length && !/\p{N}|\p{L}{3}|\p{Extended_Pictographic}/u.test(rest) ? "" : rest;
    }
    Speak.plain = plain;
    function line(text) {
        const words = Speak.on() && !settings.decoration ? plain(text) : text;
        if (words)
            read(words);
    }
    let lastPrompt = "";
    function prompt(text, ended) {
        const same = text.trim() === lastPrompt;
        lastPrompt = text.trim();
        if (asks(text))
            return read(text);
        if (Speak.on() ? settings.speak !== "all" || settings.prompts === "questions" || (same && settings.prompts === "changed")
            : same && !ended)
            return;
        line(text);
    }
    /** An ended line without the prompt that stands before it, when the next text came at once.
        A prompt counts as the same kind when only its numbers differ. */
    function withoutPrompt(text) {
        const known = lastPrompt.trim();
        // Only a sign that ends prompts. The game may also stop in the middle of a sentence.
        if (!Speak.on() || settings.prompts === "always" || !/[>\])}|%$#]$/.test(known))
            return text;
        const shape = known.replace(/[\\^$.*+?()[\]{}|\/]/g, "\\$&").replace(/\d+/g, "\\d+");
        const [found] = new RegExp("^\\s*" + shape).exec(text) ?? [];
        if (!found)
            return text;
        const same = found.trim() === known;
        lastPrompt = found.trim();
        return same || settings.prompts === "questions" ? text.slice(found.length).trim() : text;
    }
    // A line that the game has not ended, such as "Name?". It is read once it stands still,
    // and only what is new of it when it goes on.
    let open = "", heard = "", opened = 0;
    function rest(text) {
        const known = !!heard && text.startsWith(heard);
        return known ? text.slice(heard.length).trim() : text;
    }
    function openLine(text) {
        if (text === open)
            return;
        open = text;
        clearTimeout(opened);
        if (text)
            opened = window.setTimeout(() => {
                const more = rest(text);
                heard = text;
                if (more)
                    prompt(more, false);
            }, 300);
    }
    // A chat line that the game also printed is read once.
    let printed = [];
    const squeeze = (text) => text.replace(/\s+/g, " ").trim();
    /** Whether `said` is in the lines just printed. A few words can be there by chance, so they count only
        as a line of their own or as the speech of `talker`. */
    function wasPrinted(said, talker) {
        const now = performance.now();
        const lines = printed.filter(entry => now - entry.at < 3000).map(entry => entry.text).join("\n");
        const words = said.split(" "), literal = (word) => word.replace(/[\\^$.*+?()[\]{}|\/]/g, "\\$&");
        if (!said)
            return false;
        // The game may have wrapped it over more lines.
        const found = new RegExp(words.map(literal).join("\\s"), "gu");
        for (const { 0: match, index } of lines.matchAll(found)) {
            if (words.length >= 4)
                return true;
            const before = lines.slice(lines.lastIndexOf("\n", index) + 1, index);
            // The end of the line or of the quotation.
            if (!/^[^\p{L}\p{N}\n]*(\n|$)|^[.!?]*["'”’»]/u.test(lines.slice(index + match.length)))
                continue;
            if (/(^|[\])>}] ?)$/.test(before))
                return true;
            if (/[:,"'“‘«] ?$/.test(before) && (/^\W*You\b/.test(before) ||
                talker && new RegExp("(?<![\\p{L}\\p{N}])" + literal(talker) + "(?![\\p{L}\\p{N}])", "iu").test(before)))
                return true;
        }
        return false;
    }
    function chat(text) {
        if (settings.speak === "scripts")
            return;
        if (settings.speak === "chat")
            return line(text);
        setTimeout(() => {
            const whole = squeeze(text);
            // "[channel] talker → recipient: said", or the game's own line.
            const [, talker = "", said] = /^(?:\[[^\]]*\] )?(?:(.*?)(?: → .*?)?: )?(.*)$/u.exec(whole);
            if (!wasPrinted(whole, "") && !wasPrinted(said, talker))
                line(text);
        }, 500);
    }
    let last = 0;
    function messages(list) {
        const fresh = list.filter(([id]) => id > last);
        if (!fresh.length)
            return;
        // After a reload, only the end of what was already read.
        if (!last && fresh[0][0] > 1) {
            const [visit] = performance.getEntriesByType("navigation");
            fresh.splice(0, Math.max(0, fresh.length - (visit?.type === "reload" ? 3 : 32)));
            if (visit?.type !== "reload")
                tell(fill("{n} lines skipped", { n: fresh[0][0] - 1 }));
        }
        // The client keeps the newest when there are more than a screen reader could read.
        else if (last && fresh[0][0] > last + 1 && list.length >= 32 && !quiet)
            tell(fill("{n} lines skipped", { n: fresh[0][0] - last - 1 }));
        last = fresh[fresh.length - 1][0];
        const now = performance.now();
        for (const [, urgent, text, kind] of fresh) {
            if (kind === "say") {
                if (!urgent)
                    read(text);
                else {
                    remember(text);
                    tell(text, true);
                }
                continue;
            }
            if (kind === "chat") {
                chat(text);
                continue;
            }
            printed.push({ at: now, text: squeeze(text) });
            if (printed.length > 100)
                printed.shift();
            const more = kind === "echo" ? text : rest(text);
            if (kind !== "echo") {
                // The line is ended. The next one may start with the same prompt.
                heard = open = "";
                clearTimeout(opened);
            }
            if (!more)
                continue;
            if (kind === "prompt")
                prompt(more, true);
            else if (!Speak.on() || settings.speak === "all")
                line(kind === "echo" ? more : withoutPrompt(more));
        }
    }
    let connection = "", hinted = false, secret = false, listening = false;
    function update(s) {
        if (!listening) {
            // Only now, so that profile keys and menu keys are asked first.
            listening = true;
            OwnWindow.onDocument("keydown", repeat);
        }
        enabled = s.display?.interface.announcements !== false;
        settings = { ...Speak.defaults, ...s.display?.interface.reader };
        modeButton.setAttribute("aria-pressed", String(Speak.on()));
        modeButton.disabled = !s.connected || !!s.replay || !s.display;
        placeButton.hidden = statusButton.hidden = quietButton.hidden = !Speak.on();
        if (!Speak.on())
            setQuiet(false);
        messages(s.announcements ?? []);
        openLine(s.openLine ?? "");
        if (s.secret !== secret) {
            secret = s.secret;
            // After the question that the game asks with it.
            if (secret)
                setTimeout(() => { if (secret)
                    tell(t("Typing is hidden")); }, 500);
        }
        if (secret || !s.connected)
            closeReview();
        if (!hinted && settings.mode === null && s.connected && !s.replay && enabled) {
            hinted = true;
            setTimeout(() => {
                const key = modeButton.getAttribute("aria-keyshortcuts");
                if (settings.mode === null)
                    tell(key ? fill("Press {key} for screen reader mode", { key }) :
                        t("Screen reader mode is in the Options menu"));
            }, 1500);
        }
    }
    Speak.update = update;
    /** Says once that the connection changed, never the countdown. */
    function connected(state) {
        const before = connection;
        connection = state;
        if (before === state || (!before && state !== "off"))
            return;
        const key = button("reconnect").getAttribute("aria-keyshortcuts");
        if (state === "on")
            tell(t("Connected"));
        else if (state === "retry")
            tell(t("Connection lost. Trying again."), true);
        else
            tell(t("Disconnected.") + (key && current?.startupIdle?.canDial ? " " + fill("Press {key} to reconnect", { key }) : ""), true);
    }
    Speak.connected = connected;
    function sent(command) {
        if (Speak.on() && settings.own && command.trim())
            tell(command);
    }
    Speak.sent = sent;
    modeButton.onclick = async () => {
        if (!current?.display)
            return;
        const before = current.display, turnOn = !Speak.on();
        const face = { ...before.interface, reader: { ...settings, mode: turnOn } };
        if (turnOn) {
            face.announcements = true;
            if (face.reviewKey === "off")
                face.reviewKey = "f7";
        }
        try {
            const result = await fetch("/display", { method: "POST", headers: { ...auth, "Content-Type": "application/json" },
                body: JSON.stringify({ profile: current.profileGeneration, before, after: { ...before, interface: face }, persist: true }),
                signal: AbortSignal.timeout(6000) });
            if (!result.ok)
                throw Error();
            put(t(turnOn ? "Screen reader mode on. The Options menu lists its keys." : "Screen reader mode off"), true);
        }
        catch {
            put(t("Could not change this setting. Check Preferences."), true);
        }
        closeGameMenus();
        field.focus();
    };
    function place() {
        const s = current;
        const doors = ["", "open door", "closed door", "locked door"];
        let name = "", area = "", ways = [];
        if (s?.place) {
            name = roomLabel(s.place.name);
            area = s.place.area ?? "";
            ways = s.place.exits.map(([way, to, door]) => (to ? fill("{way} to {room}", { way, room: roomLabel(to) }) : way) + (doors[door] ? ", " + t(doors[door]) : ""));
        }
        else {
            const rows = s?.roomData?.gmcp.length ? s.roomData.gmcp : s?.roomData?.msdp ?? [];
            const value = (field) => rows.find(row => row.field === field)?.value ?? "";
            name = value("Name");
            area = value("Area");
            ways = rows.filter(row => row.field.startsWith("Exit · ")).map(row => row.field.slice(7).toLowerCase());
        }
        if (!name && !ways.length)
            return t("No room is known. The game sends none and the map has none.");
        return [[name, area].filter(Boolean).join(", "),
            ways.length ? t("Exits") + ": " + ways.join("; ") : t("No exits known")].filter(Boolean).join(". ");
    }
    placeButton.onclick = () => { answer(place()); };
    statusButton.onclick = () => {
        const gauges = [...document.querySelectorAll("#vitals .value")]
            .map(node => (node.firstChild?.textContent ?? "") + " " + (node.querySelector("span")?.textContent ?? ""));
        for (const bar of OwnWindow.queryAll("[role=progressbar][aria-label][aria-valuenow]")) {
            if (!bar.getClientRects().length)
                continue;
            const [now, max] = ["aria-valuenow", "aria-valuemax"].map(name => bar.getAttribute(name));
            gauges.push(bar.getAttribute("aria-label") + " " + now + (max ? " / " + max : ""));
        }
        answer(gauges.length ? gauges.join(", ") : t("The game sends no health or other gauges."));
    };
    function setQuiet(next) {
        quiet = next;
        quietButton.setAttribute("aria-pressed", String(quiet));
    }
    quietButton.onclick = () => {
        setQuiet(!quiet);
        answer(t(quiet ? "Automatic reading off" : "Automatic reading on"));
    };
    function answer(text) {
        // From the menu, go back to typing.
        if (document.activeElement?.closest("#menubar")) {
            closeGameMenus();
            field.focus();
        }
        put(text, true);
    }
    function repeat(event) {
        const digit = /^Digit(\d)$/.exec(event.code);
        if (!Speak.on() || !digit || !event.altKey || event.ctrlKey || event.shiftKey || event.metaKey || event.defaultPrevented ||
            event.isComposing || event.getModifierState("AltGraph") || current?.secret || OwnWindow.queryAll("dialog[open]").length)
            return;
        event.preventDefault();
        const back = Number(digit[1]) || 10;
        put(recent[recent.length - back] ?? t("No such line"), true);
    }
    // The game's text in a text field, where every screen reader moves by letter, word and line.
    const panel = document.createElement("section");
    panel.id = "game-text";
    // Without this role, NVDA keeps the first Escape for itself to leave its focus mode.
    panel.setAttribute("role", "application");
    panel.hidden = true;
    const title = document.createElement("h2");
    title.ariaHidden = "true"; // The panel and the field have it as their name.
    const area = document.createElement("textarea");
    area.readOnly = true;
    area.wrap = "off";
    area.setAttribute("aria-describedby", "game-text-keys");
    const keys = document.createElement("p");
    keys.id = "game-text-keys";
    panel.append(title, area, keys);
    document.body.append(panel);
    let first = 0;
    /** Opens the last lines, up to 1,000, at the newest one. */
    async function review() {
        const s = current;
        if (!s?.connected || s.secret)
            return;
        const { profileGeneration: generation, scrollRevision: revision } = s;
        let rows = s.lines.map(spans => spans.map(span => span.gone || span.timestamp ? "" : span.text).join(""));
        first = s.scrollEnd - rows.length;
        while (first > 0 && rows.length < 1000) {
            const response = await fetch("/scrollback", { method: "POST", headers: { ...auth, "Content-Type": "application/json" },
                body: JSON.stringify({ generation, revision, before: first }), signal: AbortSignal.timeout(2000) }).catch(() => undefined);
            const older = response?.ok ? await response.json() : [];
            if (!older.length || older.length > first)
                break;
            first -= older.length;
            rows = [...older, ...rows];
        }
        if (!current?.connected || current.secret)
            return;
        title.textContent = t("Game text");
        panel.setAttribute("aria-label", t("Game text"));
        area.setAttribute("aria-label", t("Game text"));
        keys.textContent = t("Enter goes to a link in the line. F7 loads new text. Escape goes back to the command line.");
        area.value = rows.join("\n");
        panel.hidden = false;
        area.focus();
        const at = area.value.lastIndexOf("\n") + 1;
        area.setSelectionRange(at, at);
        area.scrollTop = area.scrollHeight;
    }
    Speak.review = review;
    function closeReview() {
        if (panel.hidden)
            return;
        const held = panel.contains(document.activeElement);
        area.value = "";
        panel.hidden = true;
        if (held)
            field.focus();
    }
    Speak.closeReview = closeReview;
    area.onkeydown = event => {
        if (event.isComposing || event.altKey || event.ctrlKey || event.metaKey || event.shiftKey)
            return;
        if (event.key === "Escape")
            closeReview();
        else if (event.key === "F7")
            void review();
        else if (event.key === "Enter" && current) {
            const row = first + area.value.slice(0, area.selectionStart).split("\n").length - 1;
            const shown = logView.children[row - (current.scrollEnd - current.lines.length)];
            const link = shown?.querySelector("button:enabled,a[href]");
            if (link) {
                link.focus();
                closeReview();
            }
            else
                put(t("No link in this line"), true);
        }
        else
            return;
        event.preventDefault();
        event.stopPropagation();
    };
})(Speak || (Speak = {}));
