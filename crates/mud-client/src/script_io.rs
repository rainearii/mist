//! Script requests are independent of the pinned asset installer. Only the
//! session thread touches Lua. Each outstanding job owns a completion slot.
mod download;
mod files;
pub(crate) mod irc;
pub(crate) mod peers;
#[cfg_attr(target_os = "emscripten", path = "web/process.rs")]
mod process;
pub(crate) use files::Watches;
pub(crate) mod unzip;
#[cfg(target_os = "emscripten")]
use crate::web::reqwest;
use crate::Session;
use mlua::{Lua, MultiValue, Value};
use mud_lua::{automation, ret, warn, Args, Registrar, Ret};
use reqwest::{
    header::{HeaderMap, HeaderName, HeaderValue},
    Client, Method, StatusCode, Url,
};
use std::{cell::RefCell, rc::Rc, time::Duration};
use tokio::sync::mpsc;

const MAX_BODY: usize = 8 * 1024 * 1024;
const MAX_HEADERS: usize = 64 * 1024;

struct Requests {
    client: Client,
    tx: mpsc::Sender<Completion>,
    next: u64,
}

/// The background work that scripts start: downloads, file watches, processes, IRC and other profiles.
pub struct ScriptIo {
    relay: peers::Relay,
    rx: mpsc::Receiver<Completion>,
    watches: files::Watches,
    pub modules: crate::packages::modules::Modules,
    module_watches: Watches,
    processes: Rc<RefCell<process::Processes>>,
    irc: Rc<RefCell<irc::Client>>,
}

/// Finished background work, waiting for the Lua thread.
pub enum Completion {
    Response(Box<Reply>),
    Progress(download::Progress),
    Unzip(unzip::Report),
    Changed(String, u64),
    ModuleChanged(String, u64),
    Irc(u64, irc::Event),
    Peer(crate::profile_protocol::Incoming),
    Process(u64, Option<Vec<u8>>),
}

impl ScriptIo {
    /// Scripts cannot start programs until this is called.
    pub fn allow_spawn(&self) {
        self.processes.borrow_mut().allowed = true;
    }
    #[cfg(test)]
    pub fn new(session: &Session) -> crate::Result<Self> {
        Self::with_launcher(session, peers::Relay::new(false))
    }
    pub fn with_launcher(session: &Session, relay: peers::Relay) -> crate::Result<Self> {
        let (tx, rx) = mpsc::channel(8);
        let client = crate::fetch::client();
        // Unit tests use loopback fixtures. Ignore inherited proxies per
        // client, without modifying process-wide variables in parallel tests.
        #[cfg(test)]
        let client = client.no_proxy();
        let client = client
            .redirect(reqwest::redirect::Policy::none())
            .connect_timeout(Duration::from_secs(10))
            .timeout(Duration::from_secs(30))
            .user_agent(concat!("mist-client/", env!("CARGO_PKG_VERSION")))
            .build()?;
        let state = Rc::new(RefCell::new(Requests {
            client,
            tx: tx.clone(),
            next: 1,
        }));
        let r = Registrar::new(&session.lua)?;
        {
            let map = session.profile.map.borrow();
            relay.register(&session.lua, &r, &map.profile_name, map.profile_dir.clone())?;
        }
        for name in ["getHTTP", "deleteHTTP", "putHTTP", "postHTTP", "customHTTP"] {
            r.add(name, &state, submit)?;
        }
        if !download::asset_only(&session.lua) {
            r.add("downloadFile", &state, submit)?;
        }
        r.add("unzipAsync", &state, unzip::submit)?;
        // Deprecated in upstream TLuaInterpreter::showUnzipProgress.
        r.add("showUnzipProgress", &state, |lua, _, _| {
            warn(lua, "removed command, this function is now inactive and does nothing")
        })?;
        let processes = process::register(&r, tx.clone())?;
        let irc = irc::register(&r, tx.clone(), session.profile.map.borrow().profile_dir.clone())?;
        session.lua.set_app_data(Rc::downgrade(&irc));
        session
            .lua
            .set_app_data(mud_lua::config::IrcSettings(irc::config_option));
        crate::display::apply_saved_irc(session);
        let module_watches = files::registry(tx.clone(), true);
        let modules = crate::packages::modules::register(session, module_watches.clone())?;
        let watches = files::register(&r, tx)?;
        Ok(Self {
            relay,
            rx,
            watches,
            modules,
            module_watches,
            irc,
            processes,
        })
    }
    pub async fn recv(&mut self) -> Option<Completion> {
        tokio::select! {Some(event)=self.relay.recv()=>Some(event),event=self.rx.recv()=>event}
    }
    pub fn deliver(&self, session: &Session, completion: Completion) -> mlua::Result<()> {
        match completion {
            Completion::Peer(event) => peers::deliver(session, event),
            Completion::Process(id, line) => process::deliver(&self.processes, session, id, line),
            Completion::Irc(id, event) => irc::deliver(&self.irc, session, id, event),
            Completion::Response(reply) => reply.deliver(session),
            Completion::Progress(progress) => progress.deliver(session),
            Completion::Unzip(report) => report.deliver(session),
            Completion::ModuleChanged(name, id) => {
                if self.module_watches.borrow().contains(&name, id) {
                    if let Err(err) = self.modules.reload(&session.lua, &name) {
                        session
                            .profile
                            .automation
                            .borrow_mut()
                            .errors
                            .push(format!("sync {name}: {err}"));
                    }
                }
                Ok(())
            }
            Completion::Changed(name, id) => {
                if self.watches.borrow().contains(&name, id) {
                    let args = MultiValue::from_vec(vec![Value::String(session.lua.create_string(name)?)]);
                    automation::raise_event(&session.lua, &session.profile.automation, "sysPathChanged", &args);
                }
                Ok(())
            }
        }
    }
}

enum HeaderError {
    Type(mud_lua::ApiError),
    Refused(&'static str),
}

fn headers(a: &Args, pos: usize) -> Result<HeaderMap, HeaderError> {
    use HeaderError::{Refused, Type};
    let mut result = HeaderMap::new();
    if a.is_none_or_nil(pos) {
        return Ok(result);
    }
    let Some(table) = a.raw_table(pos) else {
        return Err(Type(a.type_error(pos, "headers", "a table", false)));
    };
    let mut bytes = 0;
    for pair in table.clone().pairs::<Value, Value>() {
        let (key, value) = pair.map_err(|_| Refused("invalid headers"))?;
        let Value::String(key) = key else {
            let kind = mud_lua::args::type_name(&key);
            return Err(Type(a.raise(format!(
                "bad argument #{pos} type (custom header names must be strings, got {kind})"
            ))));
        };
        bytes += key.as_bytes().len();
        if bytes > MAX_HEADERS || result.len() >= 128 {
            return Err(Refused("too many HTTP headers"));
        }
        let name = HeaderName::from_bytes(&key.as_bytes()).map_err(|_| Refused("invalid header name"))?;
        let Value::String(value) = value else {
            let kind = mud_lua::args::type_name(&value);
            // Preserve the spelling of a short, validated header name. Never include the value.
            let label = if key.as_bytes().len() <= 128 {
                format!("custom header \"{}\"", key.to_string_lossy())
            } else {
                "custom header".to_owned()
            };
            return Err(Type(a.raise(format!(
                "bad argument #{pos} type ({label} must have a string value, got {kind})"
            ))));
        };
        bytes += value.as_bytes().len();
        if bytes > MAX_HEADERS {
            return Err(Refused("too many HTTP headers"));
        }
        if matches!(
            name.as_str(),
            "host"
                | "content-length"
                | "transfer-encoding"
                | "connection"
                | "upgrade"
                | "trailer"
                | "proxy-authorization"
        ) {
            return Err(Refused("HTTP routing and framing headers are managed by the client"));
        }
        let value = HeaderValue::from_bytes(&value.as_bytes()).map_err(|_| Refused("invalid header value"))?;
        result.insert(name, value);
    }
    Ok(result)
}

// Diagnostics only. Never resolve a file URL, open a local source or echo a path.
fn unsupported_url(url: &Url, raw: &str, download: bool) -> String {
    if download && url.scheme() == "file" {
        if let Some(host) = url.host_str().filter(|h| !h.eq_ignore_ascii_case("localhost")) {
            if host.len() > 253 || !host.bytes().all(|b| b.is_ascii_alphanumeric() || b".:-[]".contains(&b)) {
                return "url is invalid, file url names a remote host".into();
            }
            return format!("url is invalid, file url names host '{host}'");
        }
        let path = url.path();
        // URL parsing can normalize repeated slashes in a file URI.
        if raw.split_once(':').is_some_and(|(_, tail)| {
            tail.starts_with("////") || tail.get(..13).is_some_and(|s| s.eq_ignore_ascii_case("//localhost//"))
        }) || path.starts_with("//")
            || path
                .get(..4)
                .is_some_and(|s| s.eq_ignore_ascii_case("/%5c") || s.eq_ignore_ascii_case("/%2f"))
        {
            return "url is invalid, file url names a network path".into();
        }
    }
    // A schemeless user:password@host is parsed with the user as its scheme.
    if raw.contains('@') || url.scheme().len() > 64 {
        return "url is invalid, unsupported scheme".into();
    }
    format!("url is invalid, unsupported scheme '{}'", url.scheme())
}

fn submit(lua: &Lua, state: &mut Requests, a: &Args) -> Ret {
    let (kind, method, pos) = match a.func() {
        "getHTTP" => ("Get", Method::GET, 1),
        "downloadFile" => ("Download", Method::GET, 2),
        "deleteHTTP" => ("Delete", Method::DELETE, 1),
        "postHTTP" => ("Post", Method::POST, 2),
        "putHTTP" => ("Put", Method::PUT, 2),
        _ => {
            let verb = a.string(1, "HTTP method")?;
            let Ok(method) = Method::from_bytes(verb.as_bytes()) else {
                return warn(lua, "invalid HTTP method");
            };
            if verb.len() > 64 || verb.eq_ignore_ascii_case("CONNECT") {
                return warn(lua, "unsupported HTTP method");
            }
            ("Custom", method, 3)
        }
    };
    let download = if kind == "Download" {
        if download::asset_only(lua) {
            return warn(lua, "downloadFile is restricted to the asset manifest");
        }
        match download::Destination::new(a.string(1, "local filename")?) {
            Ok(destination) => Some(destination),
            Err(message) => return warn(lua, message),
        }
    } else {
        None
    };
    if pos > 1
        && download.is_none()
        && !matches!(a.get(pos - 1), Some(Value::String(_)))
        && a.to_string(pos + 2).is_none()
    {
        return Err(a.type_error(pos - 1, "data to send", "string", false));
    }
    let raw = a.string(pos, "remote URL")?;
    let headers = match headers(a, pos + 1) {
        Ok(h) => h,
        Err(HeaderError::Type(error)) => return Err(error),
        Err(HeaderError::Refused(message)) => return warn(lua, message),
    };
    let upload = if pos > 1 && download.is_none() && !a.is_none_or_nil(pos + 2) {
        Some(
            a.to_string(pos + 2)
                .ok_or_else(|| a.type_error(pos + 2, "file to send", "string location", false))?,
        )
    } else {
        None
    };
    if raw.len() > 16384 {
        return warn(lua, "url is invalid, maximum length is 16384 bytes");
    }
    if raw.starts_with('/') || std::path::Path::new(&raw).is_absolute() {
        return warn(lua, "url is invalid, unsupported scheme 'file'");
    }
    let Ok(url) = Url::parse(&raw) else {
        return warn(lua, "url is invalid, expected an absolute HTTP or HTTPS URL");
    };
    if !url.username().is_empty() || url.password().is_some() {
        return warn(lua, "url is invalid, embedded credentials are forbidden");
    }
    if !matches!(url.scheme(), "http" | "https") {
        return warn(lua, unsupported_url(&url, &raw, download.is_some()));
    }
    let Ok(permit) = state.tx.clone().try_reserve_owned() else {
        return warn(lua, "script request queue is full");
    };
    let mut request = state.client.request(method.clone(), url.clone()).headers(headers);
    if pos > 1 && download.is_none() {
        let mut body = Vec::new();
        if let Some(name) = upload.as_deref().filter(|name| !name.is_empty()) {
            match crate::storage::Storage::open(std::path::Path::new(name)) {
                Ok(file) if file.contents().is_some() => body = file.contents().unwrap().to_vec(),
                _ => {
                    let base = name
                        .rsplit(['/', '\\'])
                        .next()
                        .filter(|s| {
                            s.len() <= 128 && s.bytes().all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
                        })
                        .unwrap_or("upload");
                    return warn(
                        lua,
                        format!("couldn't open '{base}' (regular file up to 8 MiB required)"),
                    );
                }
            }
        }
        if body.is_empty() {
            match a.get(pos - 1) {
                Some(Value::String(s)) if s.as_bytes().len() <= MAX_BODY => body = s.as_bytes().to_vec(),
                Some(Value::String(_)) => return warn(lua, "HTTP request exceeds 8 MiB"),
                Some(Value::Nil) if upload.is_some() => {}
                _ => return Err(a.type_error(pos - 1, "data to send", "string", false)),
            }
        }
        request = request.body(body);
    }
    let id = state.next;
    state.next += 1;
    let mut reply = Reply {
        download,
        kind,
        id,
        url: url.to_string(),
        method,
        status: None,
        headers: HeaderMap::new(),
        body: Vec::new(),
        error: None,
    };
    let tx = state.tx.clone();
    tokio::spawn(async move {
        reply.error = reply.read(request, &tx).await.err();
        if let Some(destination) = &mut reply.download {
            if reply.error.is_none() {
                destination.stage(std::mem::take(&mut reply.body)).await;
            }
        }
        permit.send(Completion::Response(Box::new(reply)));
    });
    ret(lua, (true, url.as_str(), id))
}

pub struct Reply {
    download: Option<download::Destination>,
    kind: &'static str,
    id: u64,
    url: String,
    method: Method,
    status: Option<StatusCode>,
    headers: HeaderMap,
    body: Vec<u8>,
    error: Option<String>,
}

impl Reply {
    async fn read(&mut self, request: reqwest::RequestBuilder, tx: &mpsc::Sender<Completion>) -> Result<(), String> {
        let message = |e: reqwest::Error| e.without_url().to_string();
        let mut response = request.send().await.map_err(message)?;
        let status = response.status();
        self.status = Some(status);
        self.headers = std::mem::take(response.headers_mut());
        if response.content_length().is_some_and(|n| n > MAX_BODY as u64) {
            return Err("HTTP response exceeds 8 MiB".into());
        }
        if let Some(destination) = &mut self.download {
            destination.total = response.content_length();
        }
        let mut last = 0;
        while let Some(chunk) = response.chunk().await.map_err(message)? {
            if chunk.len() > MAX_BODY - self.body.len() {
                self.body.clear();
                return Err("HTTP response exceeds 8 MiB".into());
            }
            self.body.extend_from_slice(&chunk);
            if let Some(destination) = &self.download {
                let size = self.body.len();
                if size >= last + 256 * 1024 && destination.total != Some(size as u64) {
                    let _ = tx.try_send(Completion::Progress(destination.progress(&self.url, self.id, size)));
                    last = size;
                }
            }
        }
        if !status.is_success() {
            return Err(format!("HTTP {status}"));
        }
        Ok(())
    }
    fn deliver(self, session: &Session) -> mlua::Result<()> {
        let lua = &session.lua;
        let info = lua.create_table()?;
        if let Some(status) = self.status {
            info.raw_set("status", status.as_u16())?;
            info.raw_set("reason", status.canonical_reason())?;
        }
        let headers = lua.create_table()?;
        let cookies = lua.create_table()?;
        for (k, v) in &self.headers {
            headers.raw_set(k.as_str(), lua.create_string(v.as_bytes())?)?;
            if k == "set-cookie" {
                if let Some((name, value)) = v
                    .to_str()
                    .ok()
                    .and_then(|s| s.split(';').next())
                    .and_then(|s| s.split_once('='))
                {
                    cookies.raw_set(name.trim(), value.trim())?;
                }
            }
        }
        info.raw_set("headers", headers)?;
        info.raw_set("cookies", cookies)?;
        if let Some(destination) = self.download {
            return destination.deliver(session, &self.url, self.id, info, self.error, &self.body);
        }
        let mut args = MultiValue::new();
        let bytes = |b: &[u8]| lua.create_string(b).map(Value::String);
        if let Some(message) = &self.error {
            args.push_back(bytes(message.as_bytes())?);
        }
        args.push_back(bytes(self.url.as_bytes())?);
        if self.error.is_none() {
            args.push_back(bytes(&self.body)?);
        }
        if self.kind == "Custom" {
            args.push_back(bytes(self.method.as_str().as_bytes())?);
        }
        args.push_back(Value::Table(info));
        if self.error.is_some() {
            args.push_back(bytes(&self.body)?);
        }
        args.push_back(Value::Number(self.id as f64));
        let suffix = if self.error.is_some() { "Error" } else { "Done" };
        automation::raise_event(
            lua,
            &session.profile.automation,
            &format!("sys{}Http{}", self.kind, suffix),
            &args,
        );
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use tokio::{
        io::{AsyncReadExt, AsyncWriteExt},
        net::TcpListener,
        time::timeout,
    };

    async fn next(io: &mut ScriptIo, s: &Session) {
        let result = timeout(Duration::from_secs(5), io.recv()).await.unwrap().unwrap();
        io.deliver(s, result).unwrap();
        let state = s.profile.automation.borrow();
        assert!(state.errors.is_empty(), "{:?}", state.errors);
    }

    #[tokio::test]
    async fn http_rejections_are_local_and_do_not_echo_request_data() {
        let tmp = tempfile::tempdir().unwrap();
        let s = Session::new("demo", tmp.path()).unwrap();
        let io = ScriptIo::new(&s).unwrap();
        let target = tmp.path().join("target");
        s.lua.globals().set("target", target.clone()).unwrap();
        s.lua.globals().set("home", tmp.path().to_owned()).unwrap();
        // This current-thread test never yields to an HTTP worker.
        s.lua
            .load(
                r#"
            local function refused(fragment, ok, reason, id)
                assert(ok == nil and id == nil and reason:find(fragment, 1, true), tostring(reason))
                assert(not reason:find("private", 1, true) and not reason:find(home, 1, true))
            end
            local function check(url, fragment)
                refused(fragment, getHTTP(url))
                refused(fragment, deleteHTTP(url))
                refused(fragment, putHTTP("private", url))
                refused(fragment, postHTTP("private", url))
                refused(fragment, customHTTP("REPORT", "private", url))
            end
            check("", "url is invalid")
            check("private:secret@host/x", "unsupported scheme")
            refused("unsupported scheme", downloadFile(target, "private:secret@host/x"))
            refused("url is invalid", downloadFile(target, ""))
            for _, scheme in ipairs({"ftp", "qrc", "data"}) do
                local fragment = "unsupported scheme '" .. scheme .. "'"
                local url = scheme .. ":/private"
                check(url, fragment)
                refused(fragment, downloadFile(target, url))
            end
            for _, url in ipairs({home, "file:///private", "file://localhost/private"}) do
                check(url, "unsupported scheme 'file'")
                refused("unsupported scheme 'file'", downloadFile(target, url))
            end
            refused("file url names host 'example.invalid'", downloadFile(target, "file://example.invalid/private"))
            for _, path in ipairs({"//example.invalid/private", "/%5C%5Cexample.invalid%5Cprivate",
                                    "localhost//example.invalid/private", "/%2fexample.invalid/private"}) do
                refused("file url names a network path", downloadFile(target, "file://" .. path))
            end
            check("https://user:private@example.invalid/", "credentials")
            local url = "http://127.0.0.1:1/"
            refused("couldn't open 'missing.txt'", postHTTP("private", url, {}, home .. "/private/missing.txt"))
            refused("invalid header value", getHTTP(url, {Accept = "private\r\nvalue"}))
            refused("managed by the client", getHTTP(url, {Host = "private"}))
            "#,
            )
            .exec()
            .unwrap();
        assert_eq!(io.rx.capacity(), io.rx.max_capacity());
        assert!(!target.exists());
    }

    #[tokio::test]
    async fn http_type_errors_identify_the_slot_and_check_header_names_first() {
        let tmp = tempfile::tempdir().unwrap();
        let s = Session::new("demo", tmp.path()).unwrap();
        let mut io = ScriptIo::new(&s).unwrap();
        io.rx.close();
        s.lua
            .load(
                r#"
            local url = "http://127.0.0.1:1/"
            local function bad(name, pos, reason, ...)
                local ok, err = pcall(_G[name], ...)
                local expected = name .. ": bad argument #" .. pos .. " type (" .. reason .. ")"
                assert(not ok and err == expected, tostring(err))
            end
            bad("postHTTP", 1, "data to send as string expected, got table!", {}, "ftp://example.invalid")
            local tableError = "headers as a table expected, got number!"
            bad("getHTTP", 2, tableError, url, 5)
            bad("deleteHTTP", 2, tableError, url, 5)
            bad("putHTTP", 3, tableError, "", url, 5)
            bad("postHTTP", 3, tableError, "", url, 5)
            bad("customHTTP", 4, tableError, "REPORT", "", url, 5)
            bad("customHTTP", 5, "file to send as string location expected, got boolean!", "REPORT", "", url, {}, true)
            bad("getHTTP", 2, "custom header names must be strings, got number", url, { [1] = {} })
            bad("getHTTP", 2, "custom header names must be strings, got boolean", url, { [true] = "private" })
            local prefix = 'custom header "X-Test" must have a string value, got '
            bad("getHTTP", 2, prefix .. "table", url, { ["X-Test"] = {} })
            bad("deleteHTTP", 2, prefix .. "number", url, { ["X-Test"] = 5 })
            "#,
            )
            .exec()
            .unwrap();
    }

    #[tokio::test]
    async fn request_methods_preserve_binary_payloads_and_response_shapes() {
        let tmp = tempfile::tempdir().unwrap();
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}/test", listener.local_addr().unwrap());
        let s = Session::new("demo", tmp.path()).unwrap();
        let mut io = ScriptIo::new(&s).unwrap();
        s.lua.globals().set("url", url).unwrap();
        let upload = tmp.path().join("upload");
        fs::write(&upload, b"a\0\xff").unwrap();
        s.lua.globals().set("upload", upload).unwrap();
        s.lua
            .load(
                r#"
            assert(not getHTTP("file:///tmp/example"))
            assert(not getHTTP(url,{Host="example.org"}))
            assert(not getHTTP(url,{x="invalid\r\nvalue"}))
            assert(not postHTTP(nil,url,nil,upload.."missing"))
            local bin=string.char(97,0,255)
            local h={["X-Test"]="ok"}
            local function queue(ok, actual, id)
                assert(ok and actual==url)
                waiting=id
            end
            registerAnonymousEventHandler("sysGetHttpDone",function(_,u,data,info,id)
                assert(u==url and data==bin and id==waiting and info.status==200)
                assert(info.headers["x-reply"]=="ok" and info.cookies.session=="value")
                queue(postHTTP(bin,url,h))
            end)
            registerAnonymousEventHandler("sysPostHttpDone",function(_,u,data,info,id)
                assert(data==bin and id==waiting)
                queue(putHTTP(nil,url,h,upload))
            end)
            registerAnonymousEventHandler("sysPutHttpDone",function(_,u,data,info,id)
                assert(data==bin and id==waiting)
                queue(deleteHTTP(url,h))
            end)
            registerAnonymousEventHandler("sysDeleteHttpError",function(_,message,u,info,data,id)
                assert(message:find("404") and u==url and info.status==404 and data==bin and id==waiting)
                queue(customHTTP("PATCH",bin,url,h))
            end)
            registerAnonymousEventHandler("sysCustomHttpDone",function(_,u,data,verb,info,id)
                assert(verb=="PATCH" and data==bin and id==waiting and id==5)
                done=true
            end)
            queue(getHTTP(url,h))
        "#,
            )
            .exec()
            .unwrap();
        for method in ["GET", "POST", "PUT", "DELETE", "PATCH"] {
            let (mut socket, _) = timeout(Duration::from_secs(5), listener.accept())
                .await
                .unwrap()
                .unwrap();
            let mut bytes = vec![];
            while !bytes.ends_with(b"\r\n\r\n") {
                bytes.push(socket.read_u8().await.unwrap());
            }
            let head = String::from_utf8(bytes).unwrap();
            assert!(head.starts_with(&format!("{method} /test ")));
            assert!(head.to_ascii_lowercase().contains("x-test: ok"));
            if matches!(method, "PUT" | "POST" | "PATCH") {
                let mut data = [0; 3];
                socket.read_exact(&mut data).await.unwrap();
                assert_eq!(&data, b"a\0\xff");
            }
            let status = if method == "DELETE" { "404 Not Found" } else { "200 OK" };
            socket.write_all(format!("HTTP/1.1 {status}\r\nContent-Length: 3\r\nConnection: close\r\nX-Reply: ok\r\nSet-Cookie: session=value; Path=/\r\n\r\n").as_bytes()).await.unwrap();
            socket.write_all(b"a\0\xff").await.unwrap();
            next(&mut io, &s).await;
        }
        s.lua.load("assert(done)").exec().unwrap();
    }

    #[tokio::test]
    async fn redirects_and_oversized_responses_report_errors_without_followup_requests() {
        let tmp = tempfile::tempdir().unwrap();
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}/test", listener.local_addr().unwrap());
        let s = Session::new("test", tmp.path()).unwrap();
        let mut io = ScriptIo::new(&s).unwrap();
        s.lua.globals().set("url", url).unwrap();
        s.lua
            .load(
                r#"
            registerAnonymousEventHandler("sysCustomHttpError",function(_,err,u,method,info,data,id)
                assert(u==url and method=="PATCH" and data=="")
                if id==1 then
                    assert(info.status==307 and info.headers.location=="/elsewhere")
                else
                    assert(id==2 and info.status==200 and err:find("8 MiB"))
                end
                completed=id
            end)
        "#,
            )
            .exec()
            .unwrap();
        for response in [
            "307 Temporary Redirect\r\nLocation: /elsewhere\r\nContent-Length: 0",
            "200 OK\r\nContent-Length: 8388609",
        ] {
            s.lua.load("assert(customHTTP('PATCH','',url))").exec().unwrap();
            let (mut socket, _) = timeout(Duration::from_secs(5), listener.accept())
                .await
                .unwrap()
                .unwrap();
            let mut head = vec![];
            while !head.ends_with(b"\r\n\r\n") {
                head.push(socket.read_u8().await.unwrap());
            }
            socket
                .write_all(format!("HTTP/1.1 {response}\r\nConnection: close\r\n\r\n").as_bytes())
                .await
                .unwrap();
            drop(socket);
            next(&mut io, &s).await;
        }
        s.lua.load("assert(completed==2)").exec().unwrap();
    }

    #[tokio::test]
    async fn watches_survive_path_replacement_and_can_remove_themselves() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("watched");
        fs::write(&path, b"a").unwrap();
        let s = Session::new("demo", tmp.path()).unwrap();
        let mut io = ScriptIo::new(&s).unwrap();
        s.lua.globals().set("path", path.clone()).unwrap();
        s.lua
            .load(
                r#"
            assert(not addFileWatch(path.."missing"))
            assert(addFileWatch(path) and not addFileWatch(path))
            count=0
            registerAnonymousEventHandler("sysPathChanged",function(_,p)
                assert(p==path)
                count=count+1
                if count==2 then assert(removeFileWatch(path)) end
            end)
        "#,
            )
            .exec()
            .unwrap();
        fs::remove_file(&path).unwrap();
        next(&mut io, &s).await;
        fs::write(path, b"replacement").unwrap();
        next(&mut io, &s).await;
        s.lua
            .load("assert(count==2 and not removeFileWatch(path))")
            .exec()
            .unwrap();
    }
}
