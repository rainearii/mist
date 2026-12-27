//! Plain file downloads never enter the package installer. Only the Lua thread
//! can publish the temporary file, after checking the active profile policy.
use super::*;
use mlua::IntoLuaMulti;
use std::{
    fs,
    io::{self, Write},
    path::{Path, PathBuf},
};
use tempfile::NamedTempFile;

pub(super) fn asset_only(lua: &Lua) -> bool {
    lua.app_data_ref::<crate::downloads::AssetOnly>().is_some()
}

pub struct Progress {
    url: String,
    id: u64,
    count: usize,
    total: Option<u64>,
}

impl Progress {
    pub(super) fn deliver(self, session: &Session) -> mlua::Result<()> {
        let lua = &session.lua;
        if !asset_only(lua) {
            let args = (self.url, self.count, self.total, self.id).into_lua_multi(lua)?;
            automation::raise_event(lua, &session.profile.automation, "sysDownloadFileProgress", &args);
        }
        Ok(())
    }
}

pub(super) struct Destination {
    original: String,
    path: PathBuf,
    staged: Option<io::Result<NamedTempFile>>,
    size: usize,
    pub(super) total: Option<u64>,
}

impl Destination {
    pub(super) fn new(original: String) -> Result<Self, &'static str> {
        if original.is_empty()
            || original.len() > 4096
            || original.contains('\0')
            || original.ends_with(std::path::is_separator)
            || Path::new(&original).file_name().is_none()
        {
            return Err("expected a download filename up to 4096 bytes");
        }
        let path = std::path::absolute(&original).map_err(|_| "invalid download path")?;
        Ok(Self {
            original,
            path,
            staged: None,
            size: 0,
            total: None,
        })
    }

    pub(super) fn progress(&self, url: &str, id: u64, count: usize) -> Progress {
        Progress {
            url: url.to_owned(),
            id,
            count,
            total: self.total,
        }
    }

    pub(super) async fn stage(&mut self, bytes: Vec<u8>) {
        self.size = bytes.len();
        let path = self.path.clone();
        self.staged = Some(
            crate::blocking(move || stage(&path, &bytes))
                .await
                .unwrap_or_else(|_| Err(io::Error::other("download staging interrupted"))),
        );
    }

    pub(super) fn deliver(
        mut self,
        session: &Session,
        url: &str,
        id: u64,
        info: mlua::Table,
        error: Option<String>,
        body: &[u8],
    ) -> mlua::Result<()> {
        let lua = &session.lua;
        let error = if asset_only(lua) {
            Some("downloadFile is restricted to the asset manifest".to_owned())
        } else {
            error
        };
        let (event, args) = if let Some(reason) = error {
            (
                "sysDownloadError",
                (reason, self.original, url, info, lua.create_string(body)?, id).into_lua_multi(lua)?,
            )
        } else {
            self.progress(url, id, self.size).deliver(session)?;
            let result = self
                .staged
                .take()
                .unwrap_or_else(|| Err(io::Error::other("missing staged file")))
                .and_then(|file| crate::storage::publish_new(file, &self.path).map_err(|e| e.error));
            match result {
                Ok(_) => (
                    "sysDownloadDone",
                    (self.original, self.size, info, id).into_lua_multi(lua)?,
                ),
                Err(e) => (
                    "sysDownloadError",
                    (
                        "Couldn't save to the destination file",
                        self.original,
                        e.to_string(),
                        info,
                        id,
                    )
                        .into_lua_multi(lua)?,
                ),
            }
        };
        automation::raise_event(lua, &session.profile.automation, event, &args);
        Ok(())
    }
}

fn stage(path: &Path, bytes: &[u8]) -> io::Result<NamedTempFile> {
    let parent = path.parent().ok_or(io::ErrorKind::InvalidInput)?;
    fs::create_dir_all(parent)?;
    if !parent.symlink_metadata()?.is_dir() {
        return Err(io::Error::other("expected a local download directory"));
    }
    let mut file = NamedTempFile::new_in(parent)?;
    file.write_all(bytes)?;
    file.as_file().sync_all()?;
    Ok(file)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::downloads::{Downloads, Source};
    use tokio::{
        io::{AsyncReadExt, AsyncWriteExt},
        net::TcpListener,
        time::timeout,
    };

    const MANIFEST: &[u8] = br#"{"base":"https://example.invalid/","artwork":[]}"#;

    async fn queue(s: &Session, path: &Path, response: &[u8]) {
        let server = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}/file", server.local_addr().unwrap());
        s.lua.globals().set("url", url).unwrap();
        s.lua.globals().set("file", path.to_str().unwrap()).unwrap();
        s.lua
            .load(
                r#"
            local ok, actual, id = downloadFile(file, url)
            assert(ok and actual == url and id)
            pending = id
        "#,
            )
            .exec()
            .unwrap();
        let (mut peer, _) = timeout(Duration::from_secs(5), server.accept()).await.unwrap().unwrap();
        let mut buf = [0; 4096];
        let n = peer.read(&mut buf).await.unwrap();
        assert!(buf[..n].starts_with(b"GET /file "));
        peer.write_all(response).await.unwrap();
    }

    async fn next(io: &mut ScriptIo, s: &Session) {
        let completion = timeout(Duration::from_secs(35), io.recv()).await.unwrap().unwrap();
        io.deliver(s, completion).unwrap();
        let state = s.profile.automation.borrow();
        assert!(state.errors.is_empty(), "{:?}", state.errors);
    }

    #[tokio::test]
    async fn downloads_binary_and_never_replaces_or_installs() {
        let tmp = tempfile::tempdir().unwrap();
        let file = tmp.path().join("fresh/sub/file.mpackage");
        let s = Session::new("demo", &tmp.path().join("fresh")).unwrap();
        let mut io = ScriptIo::new(&s).unwrap();
        let _assets = Downloads::new(&s, tmp.path(), None).unwrap();
        s.lua
            .load(
                r#"
            assert(not downloadFile("", "http://127.0.0.1/"))
            assert(not downloadFile("x", "file:///tmp/test"))
            assert(not downloadFile("x", "https://user:pw@example.invalid/"))
            registerAnonymousEventHandler("sysDownloadFileProgress", function(_, u,n,total,id)
                assert(u == url and id == pending and n == total)
                progress = n
            end)
            registerAnonymousEventHandler("sysDownloadDone", function(_,name,n,info,id)
                assert(name == file and n == 3 and progress == n and pending == id)
                assert(info.status == 200 and info.headers["x-flag"] == "ok")
                assert(not installPackage or not installPackage(name))
                done = id
            end)
            registerAnonymousEventHandler("sysDownloadError", function(_,reason,name,u,info,body,id)
                assert(name == file and #reason > 0)
                if reason:find("save") then
                    assert(#u > 0 and body == pending and id == nil)
                    failure = {info.status, nil, body}
                else
                    assert(u == url and pending == id)
                    failure = {info.status, body, id}
                end
            end)
        "#,
            )
            .exec()
            .unwrap();
        queue(
            &s,
            &file,
            b"HTTP/1.1 200 OK\r\nX-Flag: ok\r\nContent-Length: 3\r\n\r\na\0\xff",
        )
        .await;
        next(&mut io, &s).await;
        assert_eq!(fs::read(&file).unwrap(), b"a\0\xff");
        s.lua.load("assert(done == 1 and not failure)").exec().unwrap();
        queue(&s, &file, b"HTTP/1.1 200 OK\r\nContent-Length: 1\r\n\r\nx").await;
        next(&mut io, &s).await;
        assert_eq!(fs::read(&file).unwrap(), b"a\0\xff");
        s.lua.load("assert(done == 1 and failure[3] == 2)").exec().unwrap();
        let other = tmp.path().join("missing");
        queue(&s, &other, b"HTTP/1.1 404 Missing\r\nContent-Length: 3\r\n\r\nbad").await;
        next(&mut io, &s).await;
        s.lua
            .load("assert(failure[1] == 404 and failure[2] == 'bad' and failure[3] == 3)")
            .exec()
            .unwrap();
        queue(&s, &other, b"HTTP/1.1 200 OK\r\nContent-Length: 8388609\r\n\r\n").await;
        next(&mut io, &s).await;
        s.lua.load("assert(failure[3] == 4)").exec().unwrap();
        assert!(!other.exists());
    }

    #[tokio::test]
    async fn unknown_total_progress_cannot_race_publication() {
        let tmp = tempfile::tempdir().unwrap();
        let file = tmp.path().join("out");
        let s = Session::new("demo", tmp.path()).unwrap();
        let mut io = ScriptIo::new(&s).unwrap();
        s.lua
            .load(
                r#"
            registerAnonymousEventHandler("sysDownloadFileProgress", function(_,u,n,total,id)
                assert(n == 3 and total == nil and id == pending and u == url)
                local f = assert(io.open(file,"wb"))
                f:write("keep")
                f:close()
            end)
            registerAnonymousEventHandler("sysDownloadError", function(_,why,name,detail,info,id)
                assert(name == file and id == pending and info.status == 200)
                failed = true
            end)
        "#,
            )
            .exec()
            .unwrap();
        queue(
            &s,
            &file,
            b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n3\r\nnew\r\n0\r\n\r\n",
        )
        .await;
        next(&mut io, &s).await;
        s.lua.load("assert(failed)").exec().unwrap();
        assert_eq!(fs::read(file).unwrap(), b"keep");
    }

    #[tokio::test]
    async fn manifest_blocks_saved_alias_and_pending_publication() {
        for enabled in [true, false] {
            let tmp = tempfile::tempdir().unwrap();
            let path = tmp.path().join("queued");
            let s = Session::new("demo", tmp.path()).unwrap();
            let mut io = ScriptIo::new(&s).unwrap();
            s.lua.load("before = downloadFile").exec().unwrap();
            queue(&s, &path, b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\nok").await;
            let source = enabled.then(|| Source::Local(tmp.path().into()));
            let assets = Downloads::new(&s, tmp.path(), source).unwrap();
            assets.register(&s, MANIFEST).unwrap();
            s.lua
                .load(
                    r#"
                assert(not downloadFile(file,url))
                assert(not before(file,url))
                registerAnonymousEventHandler("sysDownloadError", function(_,reason)
                    denied = reason:find("manifest")
                end)
            "#,
                )
                .exec()
                .unwrap();
            next(&mut io, &s).await;
            s.lua.load("assert(denied)").exec().unwrap();
            assert!(!path.exists());
        }
    }

    #[tokio::test]
    async fn dropped_completion_removes_staging_and_never_publishes() {
        let tmp = tempfile::tempdir().unwrap();
        let s = Session::new("demo", tmp.path()).unwrap();
        let mut io = ScriptIo::new(&s).unwrap();
        let file = tmp.path().join("out");
        queue(&s, &file, b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\nok").await;
        let completion = timeout(Duration::from_secs(35), io.recv()).await.unwrap().unwrap();
        assert!(!file.exists());
        drop(completion);
        assert_eq!(fs::read_dir(tmp.path()).unwrap().count(), 0);
    }

    #[cfg(unix)]
    #[test]
    fn rejects_linked_destination_folder() {
        let tmp = tempfile::tempdir().unwrap();
        let link = tmp.path().join("alias");
        std::os::unix::fs::symlink(tmp.path(), &link).unwrap();
        assert!(stage(&link.join("name"), b"test").is_err());
        assert!(!tmp.path().join("name").exists());
    }
}
