//! Lua owns the handles, the session owns callback references, and Tokio
//! owns the child. No Lua handles cross the worker boundary.
use super::*;
use mlua::{Function, RegistryKey};
use std::{
    collections::HashMap,
    process::Stdio,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
};
use tokio::{
    io::{AsyncRead, AsyncReadExt, AsyncWriteExt},
    process::Command,
};

const LIMIT: usize = 64 * 1024;
/// Programs started by scripts. `allowed` is off unless the player turned it on.
pub(super) struct Processes {
    pub allowed: bool,
    tx: mpsc::Sender<Completion>,
    next: u64,
    jobs: HashMap<u64, Job>,
}

struct Job {
    callback: RegistryKey,
    task: tokio::task::JoinHandle<()>,
}
impl Drop for Job {
    fn drop(&mut self) {
        self.task.abort();
    }
}

pub(super) fn register(r: &Registrar, tx: mpsc::Sender<Completion>) -> mlua::Result<Rc<RefCell<Processes>>> {
    let state = Rc::new(RefCell::new(Processes {
        allowed: false,
        tx,
        next: 0,
        jobs: HashMap::new(),
    }));
    r.add("spawn", &state, start)?;
    Ok(state)
}

fn start(lua: &Lua, s: &mut Processes, a: &Args) -> Ret {
    if a.len() < 2 {
        return Err(a.raise("need read function and process name as parameters."));
    }
    let Some(Value::Function(reader)) = a.get(1) else {
        return Err(a.raise("need read function as first parameter."));
    };
    let mut cmd = Command::new(a.string(2, "process name")?);
    for pos in 3..=a.len() {
        cmd.arg(a.string(pos, "process argument")?);
    }
    if !s.allowed {
        return Err(a.raise("starting processes requires --allow-spawn"));
    }
    if s.jobs.len() >= 8 {
        return Err(a.raise("at most eight concurrent processes"));
    }
    let callback = lua.create_registry_value(reader.clone())?;
    let mut child = cmd
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .map_err(|e| a.raise(format!("failed to start process: {e}")))?;
    let ended_with_us = crate::end::Child::new(&child);
    let mut stdin = child.stdin.take().unwrap();
    let stdout = child.stdout.take().unwrap();
    let stderr = child.stderr.take().unwrap();
    let (input, mut rx) = mpsc::channel::<Vec<u8>>(8);
    let input = Rc::new(RefCell::new(Some(input)));
    let send = input.clone();
    let running = Arc::new(AtomicBool::new(true));
    let alive = running.clone();
    let handle = lua.create_table()?;
    handle.set(
        "send",
        lua.create_function(move |_, text: mlua::LuaString| {
            if text.as_bytes().len() > LIMIT {
                return Err(mlua::Error::runtime("process input exceeds 64 KiB"));
            }
            send.borrow()
                .as_ref()
                .ok_or_else(|| mlua::Error::runtime("process input closed"))?
                .try_send(text.as_bytes().to_vec())
                .map_err(|_| mlua::Error::runtime("process input closed or queue full"))
        })?,
    )?;
    handle.set(
        "close",
        lua.create_function(move |_, ()| {
            input.borrow_mut().take();
            Ok(())
        })?,
    )?;
    handle.set(
        "isRunning",
        lua.create_function(move |_, ()| Ok(alive.load(Ordering::Acquire)))?,
    )?;
    s.next += 1;
    let id = s.next;
    let tx = s.tx.clone();
    let task = tokio::spawn(async move {
        let feed = async move {
            while let Some(data) = rx.recv().await {
                if stdin.write_all(&data).await.is_err() {
                    break;
                }
            }
        };
        let wait = async {
            tokio::select! {
                _=child.wait()=>{},
                _=feed=>{let _=child.wait().await;}
            }
            drop(ended_with_us);
            running.store(false, Ordering::Release);
        };
        tokio::join!(wait, read(stdout, &tx, id), read(stderr, &tx, id));
        let _ = tx.send(Completion::Process(id, None)).await;
    });
    s.jobs.insert(id, Job { callback, task });
    ret(lua, handle)
}

async fn read(mut stream: impl AsyncRead + Unpin, tx: &mpsc::Sender<Completion>, id: u64) {
    let mut line = Vec::new();
    let mut buf = [0; 4096];
    while let Ok(n) = stream.read(&mut buf).await {
        if n == 0 {
            break;
        }
        for &byte in &buf[..n] {
            line.push(byte);
            if byte != b'\n' && line.len() < LIMIT {
                continue;
            }
            if tx
                .send(Completion::Process(id, Some(std::mem::take(&mut line))))
                .await
                .is_err()
            {
                return;
            }
        }
    }
    if !line.is_empty() {
        let _ = tx.send(Completion::Process(id, Some(line))).await;
    }
}

pub(super) fn deliver(state: &RefCell<Processes>, s: &Session, id: u64, line: Option<Vec<u8>>) -> mlua::Result<()> {
    let Some(line) = line else {
        state.borrow_mut().jobs.remove(&id);
        return Ok(());
    };
    let callback: Function = {
        let jobs = state.borrow();
        let Some(job) = jobs.jobs.get(&id) else { return Ok(()) };
        s.lua.registry_value(&job.callback)?
    };
    if let Err(err) = callback.call::<()>(s.lua.create_string(line)?) {
        s.profile
            .automation
            .borrow_mut()
            .errors
            .push(format!("spawn callback: {err}"));
    }
    Ok(())
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    #[tokio::test]
    async fn binary_roundtrip_and_cleanup() {
        let dir = tempfile::tempdir().unwrap();
        let s = Session::new("test", dir.path()).unwrap();
        let mut io = ScriptIo::new(&s).unwrap();
        s.lua
            .load("assert(not pcall(spawn, print, '/bin/cat'))")
            .exec()
            .unwrap();
        io.processes.borrow_mut().allowed = true;
        s.lua
            .load(
                r#"
            assert(not pcall(spawn,print,"/nonexistent/invalid"))
            lines={}
            p=spawn(function(line) table.insert(lines,line) end,"/bin/cat")
            assert(p.isRunning())
            p.send("a\000b\nlast")
            p.close()
            assert(not pcall(p.send,"no"))
            q=spawn(function(line) stderr=line end,"/bin/sh","-c","printf '%s' \"$1\" >&2","test","a b")
            q.close()
        "#,
            )
            .exec()
            .unwrap();
        tokio::time::timeout(Duration::from_secs(5), async {
            while !io.processes.borrow().jobs.is_empty() {
                let event = io.recv().await.unwrap();
                io.deliver(&s, event).unwrap();
            }
        })
        .await
        .unwrap();
        s.lua.load(r#"assert(not p.isRunning() and not q.isRunning() and stderr=="a b" and #lines==2 and lines[1]=="a\000b\n" and lines[2]=="last")"#).exec().unwrap();
    }
}
