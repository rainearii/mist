# HTTP and file events for scripts

Trusted Lua packages and startup scripts can make HTTP requests and watch
local paths. Use only scripts you trust with your files and network access.
These requests are separate from the manifest checks for installing assets.

## Parsing URLs

`require("socket.url").parse(url, defaults)` splits a URL into a Lua table.
For example, parsing `https://example.org/maps/room?level=2` returns
`/maps/room` in `path` and `level=2` in `query`. Percent escapes stay intact.
Explicit ports are strings. Missing fields retain any supplied defaults.

The parser performs no validation or network access.

## LuaSocket TCP clients

Trusted scripts can call `require("socket")` to open outbound plain TCP
connections independently of the MUD connection. The subset includes
`tcp()`, `select(readers, writers, seconds)`, `gettime()` (Unix seconds),
`skip` and a version string. Use `socket.connect(host, port)` for a blocking
connection, or create a client with `tcp()` and set a timeout before calling
`client:connect(host, port)`. Local address binding is unavailable.

Client sockets support `send`, `receive`, `settimeout`, `gettimeout`, `shutdown` and `close`.
For example, `client:shutdown("send")` signals end of input while allowing
a final response. Use `dirty()` to check for already buffered input.
`getsockname()` and `getpeername()` return the address, port and family.
`getoption` and `setoption` support `tcp-nodelay` on connected sockets.
`getstats()` returns consumed bytes, sent bytes and elapsed seconds.
`setstats(received, sent, age)` resets the supplied counters.

Read CRLF lines with `receive("*l")`, fixed lengths with `receive(n)`, or
through EOF with `receive("*a")`. Each read is limited to 16 MiB. On a
timeout, pass the third return value to the next receive as a prefix.

Call `client:settimeout(0, "t")` before connecting to use nonblocking I/O.
Wait for writability with `socket.select({}, {client}, 0)` before sending.
Host lookup is synchronous and uses the first resolved address. Blocking
calls pause the Lua thread.

`client:settimeout(seconds)` or mode `"b"` limits each underlying socket
operation. Mode `"t"` (also `"r"`) limits a whole send, receive or connect
after name resolution. Both limits apply independently, so partial progress
doesn't reset the total budget. Zero in either mode enables nonblocking I/O.
Use `nil` or a negative value to clear just that mode. `client:gettimeout()`
returns block and total seconds, with `-1` for each unset limit.

Use `socket.source("by-length", client, count)` for an exact byte count
or `socket.source("until-closed", client)` for a stream ending at EOF.
The default sink keeps the connection open. Pass `"close-when-done"`
to `socket.sink` to close it on the final nil chunk. These adapters work
with `socket.select` and reuse the existing handle and its timeouts.

`socket.try` and `socket.newtry(cleanup)` turn a failed operation into
an exception. Wrap the operation in `socket.protect` to return nil and
the reason instead. Other Lua errors still propagate.

This subset excludes TLS, listening sockets,
UDP, proxy support and LuaSocket's HTTP library. Use the client HTTP API
for HTTPS downloads.

## LTN12 streams

Use `require("ltn12")` to move chunks between strings, tables, open files
and LuaSocket adapters. For a connected TCP client with a known response
length, collect the data like this.

```lua
local socket = require("socket")
local ltn12 = require("ltn12")
local write, chunks = ltn12.sink.table()
local read = socket.source("by-length", client, length)
local ok, reason = ltn12.pump.all(read, write)
if not ok then return nil, reason end
return table.concat(chunks)
```

`pump.all` runs synchronously. Use `pump.step` for a single transfer.
A table sink retains the whole response. For large transfers, pass an
already open handle to `sink.file` instead. Both file adapters close their
handle at the end of the stream. `ltn12.BLOCKSIZE` defaults to 2,048 bytes
for file and string sources. Socket adapters use `socket.BLOCKSIZE`.

Use `source.chain` or `sink.chain` with Lua filters. An empty string drains
pending chunks and `nil` signals the end of the stream. A chained sink
passes the filter’s empty drain marker to the writer. This module provides
no file picker, network transport, MIME codecs or automatic retries.

## HTTP requests

Mist's script HTTP client, including `downloadFile`, inherits proxy
settings from the environment where Mist starts. Check `HTTP_PROXY`,
`HTTPS_PROXY`, `ALL_PROXY` and `NO_PROXY`, including lowercase forms.
The [proxy of a game](terminal.md#proxy) is not used here. For local services, include their
hosts in the bypass list, for example `NO_PROXY=localhost,127.0.0.1,::1`.
A proxy may see destination information and plaintext HTTP content.

The upstream fixture runner launches its client with an explicit environment
that omits proxy variables. Rust unit tests disable proxies on the script
HTTP client so loopback traffic stays local even on a proxy-configured host.

Register handlers before making a request. Replace the example URL with
your own endpoint. The request ID distinguishes simultaneous requests
to the same URL.

```lua
local pending
registerAnonymousEventHandler("sysGetHttpDone", function(_, url, body, response, id)
  if id == pending then
    echo("Received " .. #body .. " bytes, status " .. response.status .. "\n")
  end
end)
registerAnonymousEventHandler("sysGetHttpError", function(_, message, url, response, body, id)
  if id == pending then echo(message .. "\n") end
end)
local ok, urlOrReason, id = getHTTP("https://example.org/status", {Accept="application/json"})
if ok then pending = id else echo(urlOrReason .. "\n") end
```

| Function | Success event | Error event |
| --- | --- | --- |
| `getHTTP(url, headers)` | `sysGetHttpDone` | `sysGetHttpError` |
| `deleteHTTP(url, headers)` | `sysDeleteHttpDone` | `sysDeleteHttpError` |
| `postHTTP(data, url, headers, file)` | `sysPostHttpDone` | `sysPostHttpError` |
| `putHTTP(data, url, headers, file)` | `sysPutHttpDone` | `sysPutHttpError` |
| `customHTTP(method, data, url, headers, file)` | `sysCustomHttpDone` | `sysCustomHttpError` |

The optional headers table maps names to values. A nonempty upload file
takes precedence over the data string. Uploads use regular files and reject
symlinks. File reads happen during submission. The network transfer runs
asynchronously. Callbacks run on the Lua thread while the session is active.

- Success handlers receive the event name, URL, binary body, response table
  and numeric request ID. Custom methods insert the method before the table.
- Error handlers receive the event name, message, URL, optional custom
  method, response table, binary body and ID.
- The response has lowercase `headers`, `cookies` from this response only,
  and HTTP `status` and a standard `reason` when available. Repeated header
  names retain the last value. Cookies are not automatically sent later.
- Only 2xx replies count as success. Redirects raise an error with the
  location header. The client accepts absolute HTTP and HTTPS URLs without
  credentials. It manages routing and framing headers and rejects CONNECT.
- Requests and responses each have an 8 MiB body limit. The client accepts
  up to 128 request headers totalling 64 KiB. The connection timeout is
  10 seconds and the whole request has 30 seconds. Eight completion slots
  are shared with file events and ZIP jobs. A full queue returns nil and a message.

## Download a file

In a profile without a startup asset manifest or an explicit asset source,
`downloadFile(filename, url[, headers])` schedules a regular HTTP or HTTPS
GET. It returns true, the request URL and an ID, or nil and an explanation.
The HTTP limits, timeout and redirect policy above apply. Local `file:`
URLs are unsupported. The optional headers table is a client extension.

```lua
local pending
registerAnonymousEventHandler("sysDownloadDone", function(_, path, size, info, id)
  if pending and id == pending then
    echo("Saved " .. size .. " bytes to " .. path .. "\n")
  end
end)
local path = getMudletHomeDir() .. "/downloads/news.txt"
local ok, urlOrReason, id = downloadFile(path, "https://example.org/news.txt")
if ok then pending = id else echo(urlOrReason .. "\n") end
```

- `sysDownloadFileProgress` supplies URL, received bytes, total bytes
  (nil when unknown) and ID. Intermediate updates may be skipped.
- `sysDownloadDone` supplies the original filename, saved byte count,
  response table and ID.
- On HTTP failure, `sysDownloadError` supplies a message, filename, URL,
  response table, error body and ID. On a local save failure, the arguments
  are message, filename, filesystem detail, response table and ID.

The client resolves the destination at submission, creates missing parent
directories after a successful response, then stages the file in the
destination directory. It rejects a symlink as the immediate parent.
Existing files and links are never replaced, even when another writer
creates the destination during the transfer. A dropped completion leaves
no published file. Downloading an archive grants no installation rights.

With a startup asset manifest, `--asset-dir` or `--download-assets`,
`downloadFile` is reserved for verified assets. An unlisted URL fails
without starting a general request. Asset transfers keep their separate
event signatures and installer rules.

## File watches

```lua
local path = getMudletHomeDir() .. "/notes.txt"
registerAnonymousEventHandler("sysPathChanged", function(_, changed)
  if changed == path then echo("Notes changed\n") end
end)
local ok, reason = addFileWatch(path)
if not ok then echo((reason or "Already watching") .. "\n") end
```

The file or directory must exist when registered. Use `removeFileWatch(path)`
with the original spelling to stop watching. The client checks metadata
about every half second and follows deletion and recreation at the same
path. Directory watches are nonrecursive. Changes between polls may merge
or be missed. Each running profile can watch up to 128 paths.

## ZIP extraction

Use `unzip(source, destination)` on trusted local archives when the destination
already exists. It runs synchronously and can replace files. A failed entry
returns `nil, message` at the end and other entries may already be installed.
Use a private directory where other processes cannot swap paths during extraction.
The read-only `zip.open` interface offers one-based `stat` and `open`,
`get_num_files`, counted entry reads and `close`. Limits per archive handle
are 32 MiB input, 4096 entries, 16 MiB per file and 64 MiB of reads.

Use `unzipAsync(source, destination)` to unpack a trusted local ZIP into
a **new directory**. Register the handlers before queuing the job.

```lua
local home = getMudletHomeDir()
local archive = home .. "/portraits.zip"
registerAnonymousEventHandler("sysUnzipDone", function(_, file, folder)
  if file == archive then echo("Portraits ready in " .. folder .. "\n") end
end)
registerAnonymousEventHandler("sysUnzipError", function(_, file, folder)
  if file == archive then echo("Could not unpack into " .. folder .. "\n") end
end)
local queued, reason = unzipAsync(archive, home .. "/portraits")
if not queued then echo(reason .. "\n") end
```

- The call returns true when queued. Invalid paths and a full request
  queue return nil and a message. ZIP jobs share the eight HTTP and file
  completion slots. Keep the session active to receive the event.
- The events receive the original archive name and destination with a
  trailing slash. On Windows the destination uses forward slashes.
  Relative paths resolve from the working directory at submission.
- Use a regular ZIP file and a trusted parent directory. The worker
  stages files beside the destination and publishes them together after
  successful extraction. An existing destination, even an empty one,
  produces `sysUnzipError`. Parent directories may be created.
- Limits are 32 MiB per archive, 4096 entries, 16 MiB per file, 64 MiB
  expanded in total and 64 path components. The reader accepts stored
  and deflated files. It rejects encrypted entries, symlinks, absolute
  paths, parent traversal, backslashes and Windows device names. It
  does not restore executable bits or run code.
- Mudlet retired its internal `showUnzipProgress()` command. Calling it
  returns nil and the upstream compatibility message.

## Child processes

Use `--allow-spawn` only with trusted code. It enables Lua to run local
programs as your user, with the client's environment and working directory.
Without the switch, `spawn()`, `os.execute()` and `io.popen()` remain
callable and raise an error naming `--allow-spawn`. The host applies the
setting before loading packages, scripts or automation. MCP execution
shares the same session. The standard library entries in `package.loaded`
use the same functions. With permission, `os.execute` and `io.popen`
use their native shell semantics. Never pass game text to the shell.
Lua still has unrestricted file access. This setting provides no sandbox.

```lua
local child = spawn(function(bytes) echo(bytes) end, "/bin/cat")
child.send("hello\n")
child.close()
```

Supply a callback, an executable and separate arguments. No shell is
inserted. Start failures raise a Lua error. Each process has a queue for
eight writes of up to 64 KiB each. Sending to a full or closed queue
raises an error. Calling `close()` drains queued input and closes stdin.
Use `isRunning()` to check the child. Output may still arrive after exit.

The callback runs on the session thread for both output streams. It keeps
line endings and binary data, flushes a final unterminated line, and splits
long lines into 64 KiB chunks. Ordering between stdout and stderr depends
on scheduling. At most eight children can be active or awaiting output
delivery. Session shutdown cancels direct children, without managing
grandchildren.
