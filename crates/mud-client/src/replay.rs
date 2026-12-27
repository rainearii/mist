//! Mudlet QDataStream recordings, including the older 64-bit interval variant.
//! Validate every frame before running any of its game data through Lua.
use crate::{downloads, links, screen, script_io, storage, walking, Command, Input, Session};
use mud_lua::{ret, warn, Registrar};
use serde::Serialize;
use std::{
    cell::RefCell,
    io::{self, Read},
    path::{Path, PathBuf},
    rc::Rc,
    time::{Duration, Instant},
};

const LIMIT: u64 = 128 * 1024 * 1024;
struct Frame {
    at: u64,
    start: usize,
    end: usize,
}
pub struct Recording {
    source: PathBuf,
    bytes: Vec<u8>,
    frames: Vec<Frame>,
}

fn frames(bytes: &[u8], wide: bool) -> Option<Vec<Frame>> {
    let mut pos = 0;
    let mut result = Vec::new();
    let mut at = 0;
    while pos < bytes.len() {
        if result.len() >= 1_000_000 {
            return None;
        }
        if wide {
            if bytes.get(pos..pos + 4)? != [0; 4] {
                return None;
            }
            pos += 4;
        }
        let delay = i32::from_be_bytes(bytes.get(pos..pos + 4)?.try_into().ok()?);
        let size = u32::from_be_bytes(bytes.get(pos + 4..pos + 8)?.try_into().ok()?) as usize;
        if delay < 0 || size > 1024 * 1024 {
            return None;
        }
        at += delay as u64;
        pos += 8;
        let end = pos + size;
        if end > bytes.len() {
            return None;
        }
        result.push(Frame { at, start: pos, end });
        pos = end;
    }
    // A crash can leave a zero-filled file that parses as empty frames.
    // Keep empty timing frames only if some frame actually carries data.
    result.iter().any(|frame| frame.start != frame.end).then_some(result)
}

impl Recording {
    /// Each packet with its time since the start, in milliseconds.
    pub fn packets(&self) -> impl Iterator<Item = (u64, &[u8])> {
        self.frames.iter().map(|f| (f.at, &self.bytes[f.start..f.end]))
    }

    pub fn open(path: &Path) -> io::Result<Self> {
        let file = storage::regular(path, false)?;
        let mut bytes = Vec::new();
        file.take(LIMIT + 1).read_to_end(&mut bytes)?;
        if bytes.len() as u64 > LIMIT {
            return Err(io::Error::other("replay exceeds 128 MiB"));
        }
        let mut frames = frames(&bytes, false)
            .or_else(|| frames(&bytes, true))
            .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "invalid or truncated Mudlet replay"))?;
        // Old recordings can contain login messages. Compact their validated
        // payloads in memory before exposing them to the game VM. A split SB
        // moves to the packet containing its end. Keep all timestamps intact.
        let mut filter = crate::capture::privacy::Filter::default();
        let mut used = 0;
        for frame in &mut frames {
            let clean = filter.feed(&bytes[frame.start..frame.end], true);
            let end = used + clean.len();
            debug_assert!(end <= frame.end);
            bytes[used..end].copy_from_slice(&clean);
            frame.start = used;
            frame.end = end;
            used = end;
        }
        bytes.truncate(used);
        Ok(Self {
            source: path.to_owned(),
            bytes,
            frames,
        })
    }
}

/// The recording chosen before connecting, by the player or a script.
pub struct Startup {
    root: PathBuf,
    selected: Option<Recording>,
    locked: bool,
    repeat: Option<PathBuf>,
}

impl Startup {
    pub fn register(
        s: &Session,
        path: Option<&Path>,
        home: &Path,
        rewind: Option<&Recording>,
    ) -> crate::Result<Rc<RefCell<Self>>> {
        let startup = Rc::new(RefCell::new(Self {
            root: std::path::absolute(home.join("log"))?,
            selected: if rewind.is_none() {
                path.map(Recording::open).transpose()?
            } else {
                None
            },
            locked: rewind.is_some() && path.is_some(),
            repeat: rewind.map(|old| old.source.clone()),
        }));
        let r = Registrar::new(&s.lua)?;
        for name in ["loadReplay", "loadRawFile"] {
            r.add(name, &startup, |lua, state, a| {
                let path = a.string(1, "replay file name")?;
                if state.locked || state.selected.is_some() {
                    return warn(lua, "select one replay before connecting");
                }
                if path.is_empty() {
                    return warn(lua, "a blank string is not a valid replay file name");
                }
                let file = state.root.join(path);
                // A repeated loadReplay call can only acknowledge the original
                // recording. The player retains the validated bytes in memory.
                if let Some(original) = &state.repeat {
                    if &file != original {
                        return warn(lua, "cannot change recording during rewind");
                    }
                    state.locked = true;
                    return ret(lua, true);
                }
                match Recording::open(&file) {
                    Ok(recording) => {
                        state.selected = Some(recording);
                        ret(lua, true)
                    }
                    Err(e) if e.kind() == io::ErrorKind::InvalidData => warn(lua, "replay file seems to be corrupt"),
                    Err(e) => warn(lua, format!("Cannot read file: {e}")),
                }
            })?;
        }
        Ok(startup)
    }
    /// Also stops scripts from choosing another.
    pub fn take(&mut self) -> Option<Recording> {
        self.locked = true;
        self.selected.take()
    }
}

#[derive(Serialize)]
pub struct View {
    restart_failed: bool,
    skipping: bool,
    paused: bool,
    speed: f64,
    idle_cap_ms: Option<u64>,
    elapsed: u64,
    duration: u64,
    index: usize,
    count: usize,
}

struct Player {
    data: Recording,
    index: usize,
    elapsed: Duration,
    last: Instant,
    skip_to: Option<Duration>,
    paused: bool,
    speed: f64,
    idle_cap: Option<Duration>,
}
impl Player {
    fn update(&mut self, now: Instant) {
        if !self.paused && self.skip_to.is_none() {
            self.elapsed += now.duration_since(self.last).mul_f64(self.speed);
        }
        self.last = now;
    }
    // Limit only the time spent waiting between packets. Keep the original
    // frame times for seeks, stepping, and the clock shown by the viewer.
    fn deadline(&self) -> Option<Duration> {
        let at = Duration::from_millis(self.data.frames.get(self.index)?.at);
        let Some(cap) = self.idle_cap else { return Some(at) };
        let previous = if self.index == 0 {
            0
        } else {
            self.data.frames[self.index - 1].at
        };
        Some(at.min(Duration::from_millis(previous) + cap))
    }

    fn delay(&self) -> Option<Duration> {
        Some(self.deadline()?.saturating_sub(self.elapsed).div_f64(self.speed))
    }
    fn advance(&mut self, session: &mut Session, step: bool) -> io::Result<()> {
        if let Some(frame) = self.data.frames.get(self.index) {
            if step {
                self.elapsed = Duration::from_millis(frame.at);
            }
            session.replay_packet(&self.data.bytes[frame.start..frame.end])?;
            self.index += 1;
            if self.index == self.data.frames.len() {
                session.flush_server_wrap();
            }
        }
        Ok(())
    }
    fn forward(&mut self, seconds: u64) {
        let end = Duration::from_millis(self.data.frames.last().unwrap().at);
        self.skip_to = Some((self.skip_to.unwrap_or(self.elapsed) + Duration::from_secs(seconds)).min(end));
    }

    // The recording clock can move between a browser snapshot and submission.
    // Ignore overtaken or out-of-range targets without interrupting playback.
    fn seek(&mut self, milliseconds: u64) {
        let target = Duration::from_millis(milliseconds);
        if self.skip_to.is_none() && target > self.elapsed && milliseconds <= self.data.frames.last().unwrap().at {
            self.skip_to = Some(target);
        }
    }

    fn can_rewind(&self, ms: u64) -> bool {
        self.skip_to.is_none()
            && ms <= self.data.frames.last().unwrap().at
            && ((ms == 0 && (self.index > 0 || !self.elapsed.is_zero())) || Duration::from_millis(ms) < self.elapsed)
    }

    fn rewind(&mut self, ms: u64) {
        self.index = 0;
        self.elapsed = Duration::ZERO;
        self.last = Instant::now();
        self.paused = true;
        // Zero means the initial paused state, before even zero-delay packets.
        self.skip_to = (ms != 0).then(|| Duration::from_millis(ms));
    }

    fn pending_through(&self, target: Duration) -> bool {
        self.data
            .frames
            .get(self.index)
            .is_some_and(|frame| Duration::from_millis(frame.at) <= target)
    }

    // Keep handling timers, UI commands and cancellation even for dense recordings.
    // Deliver every packet through the same parser and scripts as normal playback.
    fn pump(&mut self, session: &mut Session) -> io::Result<()> {
        if self.paused && self.skip_to.is_none() {
            return Ok(());
        }
        let target = self.skip_to.unwrap_or(self.elapsed);
        for _ in 0..32 {
            if self.skip_to.is_some() {
                if !self.pending_through(target) {
                    break;
                }
            } else if self.deadline().is_some_and(|deadline| deadline <= self.elapsed) {
                // When the cap expires, jump through silence only. A manual
                // seek inside that gap must never overshoot its target.
                self.elapsed = self.elapsed.max(Duration::from_millis(self.data.frames[self.index].at));
            } else {
                break;
            }
            self.advance(session, self.skip_to.is_some())?;
        }
        if self.skip_to.is_some() && !self.pending_through(target) {
            self.elapsed = target;
            self.skip_to = None;
            self.last = Instant::now();
        }
        Ok(())
    }

    fn view(&self) -> View {
        let duration = self.data.frames.last().unwrap().at;
        View {
            restart_failed: false,
            skipping: self.skip_to.is_some(),
            paused: self.paused,
            speed: self.speed,
            idle_cap_ms: self.idle_cap.map(|d| d.as_millis() as u64),
            elapsed: duration.min(self.elapsed.as_millis() as u64),
            duration,
            index: self.index,
            count: self.data.frames.len(),
        }
    }
}

fn restart(
    options: &crate::Options,
    data: &Recording,
    storage: Option<&storage::Storage>,
) -> crate::Result<crate::Startup> {
    let relay = script_io::peers::Relay::new(false);
    let next = crate::prepare_session(options, &relay, None, Some((data, storage)))?;
    if crate::destinations::control(&next.session).borrow().closing() {
        return Err("startup requested close".into());
    }
    Ok(next)
}

pub async fn play(
    session: &mut Session,
    recording: Recording,
    options: &crate::Options,
    mut input: Input,
    mut downloads: downloads::Downloads,
    mut scripts: script_io::ScriptIo,
    storage: Option<&storage::Storage>,
) -> crate::Result<()> {
    let web = matches!(input, Input::Web(_));
    let mut player = Player {
        data: recording,
        index: 0,
        elapsed: Duration::ZERO,
        last: Instant::now(),
        skip_to: None,
        paused: web,
        speed: options.speed,
        idle_cap: options.replay_idle_cap,
    };
    let mut restart_failed = false;
    let mut links = links::Links::default();
    let walk = walking::Walk::default();
    let mut publish = Instant::now();
    loop {
        let now = Instant::now();
        player.update(now);
        player.pump(session)?;
        if session.take_stop() {
            publish = now;
        }
        session.tick();
        if crate::destinations::control(session).borrow().closing() {
            break;
        }
        session.take_output();
        crate::display(session, &input)?;
        let done = player.delay().is_none();
        if done && !web {
            break;
        }
        if done {
            player.paused = true;
        }
        let mut wait = session
            .profile
            .automation
            .borrow()
            .next_timer_in()
            .unwrap_or(Duration::from_secs(60));
        if let Some(remaining) = session.server_wrap_wait() {
            wait = wait.min(remaining);
        }
        if player.skip_to.is_some() {
            wait = Duration::ZERO;
        } else if !player.paused {
            wait = wait.min(player.delay().unwrap());
        }
        if let Input::Web(ui) = &input {
            if now >= publish {
                let mut view = player.view();
                view.restart_failed = restart_failed;
                session.lua.set_app_data(view);
                screen::publish(ui, &mut links, session, &walk, &serde_json::Value::Null);
                publish = now + Duration::from_millis(100);
            }
            wait = wait.min(publish.saturating_duration_since(Instant::now()));
        }
        tokio::select! {
            _=tokio::time::sleep(wait)=>{},
            Some(c)=downloads.recv()=>c.deliver(session)?,
            Some(c)=scripts.recv()=>scripts.deliver(session,c)?,
            command=input.recv(),if web=>match command?{
                Some(Command::PauseAutomation{generation,paused})=>{
                    if crate::pause_automation(session,&input,generation,paused) { publish = Instant::now(); }
                }
                Some(Command::SwitchOn{call})=>{
                    if crate::switch_on(session,call) { publish = Instant::now(); }
                }
                Some(Command::Replay{action,speed,target,generation})=>{
                    let Input::Web(ui) = &mut input else { continue };
                    if generation != ui.generation { continue; }
                    if action == "rewind" {
                        let Some(ms) = target else { continue };
                        if !player.can_rewind(ms) { continue; }
                        // Never call the connection loop. Build a fresh offline
                        // profile first and keep this one if startup fails.
                        player.paused = true;
                        publish = Instant::now();
                        let next = restart(options,&player.data,storage);
                        player.last = Instant::now();
                        let next = match next {
                            Ok(s) => s,
                            Err(error) => {
                                eprintln!("Replay restart failed: {}", error.to_string().escape_default());
                                restart_failed = true;
                                continue;
                            }
                        };
                        restart_failed = false;
                        *session = next.session;
                        scripts = next.scripts;
                        downloads = next.downloads;
                        links = links::Links::default();
                        *ui.art.lock().unwrap() = std::sync::Arc::new(next.art);
                        ui.generation += 1;
                        let mut quitting = false;
                        while let Ok(command) = ui.input.try_recv() {
                            quitting |= matches!(command, Command::Quit);
                        }
                        if quitting { break; }
                        player.rewind(ms);
                        continue;
                    }
                    if done { continue; }
                    restart_failed = false;
                    player.update(Instant::now());
                    match action.as_str(){
                        "pause"|"play"|"step"=>{
                            player.skip_to=None;
                            player.paused=action!="play";
                            if action=="step" {player.advance(session,true)?;}
                        }
                        "seek"=>if let Some(ms)=target {player.seek(ms);},
                        "forward10"=>player.forward(10),
                        "forward60"=>player.forward(60),
                        "idleCap"=>player.idle_cap=target.map(Duration::from_millis),
                        "speed"=>if let Some(rate)=speed {player.speed=rate;},
                        _=>{}
                    }
                    publish=Instant::now();
                }
                Some(Command::ShareText{revision,text})=>crate::sharing::import(session,revision,text),
                Some(Command::DismissLink{id})=>crate::sharing::dismiss(session,id),
                Some(Command::Focus{focused})=>crate::attention::focus(session,focused),
                Some(Command::MousePosition{x,y}) => screen::mouse_position(session,x,y),
                Some(Command::Resize{cols,rows,width,height,device}) => {
                    screen::resize(session,cols,rows,width,height,device)?;
                }
                Some(Command::Scrollback{request,reply})=>{
                    if let Input::Web(ui) = &input { request.answer(ui,session,reply); }
                }
                Some(Command::Page{revision,to})=>screen::page(session,revision,to),
                Some(Command::Latest{revision})=>{
                    let mut windows=session.profile.windows.borrow_mut();
                    if windows.main.scroll_revision==revision{windows.main.scroll_to(None);}
                }
                None|Some(Command::Quit)=>break,
                _=>{}
            }
        }
    }
    Ok(())
}

/// Keep recordings readable by the same bounded parser, even when a
/// reconnect begins a new Telnet stream or a write runs out of disk space.
pub struct Recorder {
    pub(super) path: PathBuf,
    file: std::fs::File,
    start: Instant,
    last_ms: u64,
    pub(super) written: u64,
    count: usize,
}
impl Recorder {
    /// Never overwrites a file. Retries get a numbered suffix.
    pub fn create(path: &Path, attempt: usize) -> io::Result<Self> {
        let mut name = path.as_os_str().to_owned();
        if attempt != 0 {
            name.push(format!(".{attempt}"));
        }
        let mut open = std::fs::OpenOptions::new();
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            open.mode(0o600);
        }
        let file = open.write(true).create_new(true).open(&name).map_err(|e| {
            io::Error::new(
                e.kind(),
                format!("cannot create recording {}: {e}", Path::new(&name).display()),
            )
        })?;
        eprintln!(
            "Recording incoming game data to {}. Keep this file private.",
            Path::new(&name).display()
        );
        Ok(Self {
            path: PathBuf::from(name),
            file,
            start: Instant::now(),
            last_ms: 0,
            written: 0,
            count: 0,
        })
    }
    pub fn start(&mut self) {
        self.start = Instant::now();
    }
    /// Fails above 1 MiB in one packet, 1,000,000 packets or the size limit.
    pub fn append(&mut self, data: &[u8], now: Instant) -> io::Result<()> {
        use std::io::Write;
        if data.is_empty() {
            return Ok(());
        }
        let ms = now.duration_since(self.start).as_millis() as u64;
        let delay = i32::try_from(ms - self.last_ms).map_err(|_| io::Error::other("replay interval too long"))?;
        let next = self.written + 8 + data.len() as u64;
        if data.len() > 1024 * 1024 || next > LIMIT || self.count >= 1_000_000 {
            return Err(io::Error::other("replay size or packet limit reached"));
        }
        let mut packet = Vec::with_capacity(8 + data.len());
        packet.extend_from_slice(&delay.to_be_bytes());
        packet.extend_from_slice(&(data.len() as u32).to_be_bytes());
        packet.extend_from_slice(data);
        if let Err(e) = self.file.write_all(&packet) {
            self.file.set_len(self.written)?;
            return Err(e);
        }
        self.written = next;
        self.count += 1;
        self.last_ms = ms;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn legacy_replay_scrubs_split_login_and_hidden_text_before_dispatch() {
        let home = tempfile::tempdir().unwrap();
        let path = home.path().join("old.dat");
        let mut raw = vec![];
        for chunk in [
            b"safe\xff\xfa\xc9Char.".as_slice(),
            b"Login hidden\xff",
            b"\xf0\xff\xfb\x01hidden\xff\xfc\x01end",
        ] {
            raw.extend(50i32.to_be_bytes());
            raw.extend((chunk.len() as u32).to_be_bytes());
            raw.extend(chunk);
        }
        std::fs::write(&path, &raw).unwrap();
        let data = Recording::open(&path).unwrap();
        assert_eq!(data.bytes, b"safeend");
        assert_eq!(data.frames.iter().map(|f| f.at).collect::<Vec<_>>(), [50, 100, 150]);
        assert_eq!(std::fs::read(&path).unwrap(), raw);
    }

    #[test]
    fn replay_rejects_empty_payloads_before_selecting_a_recording() {
        let home = tempfile::tempdir().unwrap();
        let log = home.path().join("log");
        std::fs::create_dir(&log).unwrap();
        std::fs::write(log.join("zero.dat"), [0; 64]).unwrap();
        let mut valid = vec![0; 8];
        valid.extend_from_slice(b"\0\0\0\0\0\0\0\x01x");
        std::fs::write(log.join("valid.dat"), valid).unwrap();
        let session = Session::new("Replay", home.path()).unwrap();
        Startup::register(&session, None, home.path(), None).unwrap();
        session
            .lua
            .load(
                r#"
            local ok, err = loadReplay("")
            assert(not ok and err == "a blank string is not a valid replay file name")
            ok, err = loadReplay("absent.dat")
            assert(not ok and err:find("Cannot read file", 1, true))
            ok, err = loadReplay("zero.dat")
            assert(not ok and err:find("replay file seems to be corrupt", 1, true))
            assert(loadReplay("valid.dat"))
        "#,
            )
            .exec()
            .unwrap();
    }

    #[test]
    fn repeated_lua_selection_only_acknowledges_the_original_recording_once() {
        let home = tempfile::tempdir().unwrap();
        let session = Session::new("Replay", home.path()).unwrap();
        let mut data = sample_player().data;
        data.source = home.path().join("log/original.dat");
        let startup = Startup::register(&session, None, home.path(), Some(&data)).unwrap();
        session
            .lua
            .load(
                r#"
            assert(not loadReplay("another.dat"))
            assert(loadRawFile("original.dat"))
            assert(not loadReplay("original.dat"))
        "#,
            )
            .exec()
            .unwrap();
        assert!(startup.borrow_mut().take().is_none());
    }

    fn sample_player() -> Player {
        Player {
            data: Recording {
                source: PathBuf::new(),
                frames: vec![Frame {
                    at: 4500,
                    start: 0,
                    end: 0,
                }],
                bytes: vec![],
            },
            index: 0,
            elapsed: Duration::from_millis(1250),
            last: Instant::now(),
            skip_to: None,
            paused: true,
            speed: 2.0,
            idle_cap: None,
        }
    }

    #[test]
    fn idle_limit_keeps_seek_coordinates_and_short_delays() {
        let home = tempfile::tempdir().unwrap();
        let mut session = Session::new("Replay", home.path()).unwrap();
        let mut player = sample_player();
        for at in [4600, 3600000] {
            player.data.frames.push(Frame { at, start: 0, end: 0 });
        }
        assert_eq!(player.delay(), Some(Duration::from_millis(1625)));
        player.idle_cap = Some(Duration::from_secs(2));
        assert_eq!(player.delay(), Some(Duration::from_millis(375)));
        player.elapsed = Duration::from_secs(2);
        player.pump(&mut session).unwrap();
        assert_eq!(player.index, 0);
        player.paused = false;
        player.pump(&mut session).unwrap();
        assert_eq!((player.index, player.view().elapsed), (1, 4500));
        assert_eq!(player.delay(), Some(Duration::from_millis(50)));
        player.paused = true;
        player.seek(300_000);
        player.pump(&mut session).unwrap();
        assert_eq!((player.index, player.view().elapsed), (2, 300_000));
        assert_eq!(player.delay(), Some(Duration::ZERO));
        player.paused = false;
        player.pump(&mut session).unwrap();
        assert_eq!((player.index, player.view().elapsed), (3, 3600000));
        player.rewind(1000);
        player.pump(&mut session).unwrap();
        assert!(player.paused);
        assert_eq!((player.index, player.view().elapsed), (0, 1000));
        assert_eq!(player.delay(), Some(Duration::from_millis(500)));
    }

    #[test]
    fn no_wait_playback_yields_in_batches_and_never_drops_packets() {
        let home = tempfile::tempdir().unwrap();
        let mut session = Session::new("Replay", home.path()).unwrap();
        let mut player = sample_player();
        player.data.frames = (1..=70)
            .map(|n| Frame {
                at: n * 90000,
                start: 0,
                end: 0,
            })
            .collect();
        player.idle_cap = Some(Duration::ZERO);
        player.paused = false;
        for expected in [32, 64, 70] {
            assert_eq!(player.delay(), Some(Duration::ZERO));
            player.pump(&mut session).unwrap();
            assert_eq!(player.index, expected);
            assert_eq!(player.view().elapsed, expected as u64 * 90000);
        }
        assert_eq!(player.delay(), None);
    }

    #[test]
    fn idle_cap_only_accepts_valid_replay_options() {
        let parse = |args: &[&str]| crate::parse(args.iter().map(std::ffi::OsString::from));
        let flag = "--replay-idle-cap";
        let options = parse(&["--replay", "demo.dat", flag, "0.25"]).unwrap().unwrap();
        assert_eq!(options.replay_idle_cap, Some(Duration::from_millis(250)));
        for invalid in ["NaN", "-1", "infinity", "", "2147484"] {
            assert!(parse(&["--replay", "demo.dat", flag, invalid]).is_err());
        }
        assert!(parse(&["--replay", "demo.dat", flag, "0", flag, "1"]).is_err());
        assert!(parse(&["localhost", "23", flag, "2"]).is_err());
    }

    #[test]
    fn rewind_pauses_and_resets_packet_position() {
        let mut player = sample_player();
        player.paused = false;
        player.index = 1;
        assert!(player.can_rewind(1200));
        assert!(!player.can_rewind(1250));
        assert!(!player.can_rewind(u64::MAX));
        player.rewind(1200);
        assert!(player.paused);
        assert_eq!(player.index, 0);
        assert_eq!(player.speed, 2.0);
        assert_eq!(player.skip_to, Some(Duration::from_millis(1200)));
        assert!(!player.can_rewind(0));
        player.skip_to = None;
        player.data.frames[0].at = 0;
        player.index = 1;
        assert!(player.can_rewind(0));
        player.rewind(0);
        assert_eq!(player.index, 0);
        assert_eq!(player.skip_to, None);
        assert!(!player.can_rewind(0));
    }

    #[test]
    fn absolute_seek_ignores_stale_and_out_of_range_times() {
        let mut player = sample_player();
        for time in [0, 1249, 1250, 4501, u64::MAX] {
            player.seek(time);
            assert_eq!(player.skip_to, None);
        }
        player.seek(4500);
        player.seek(2000);
        assert_eq!(player.skip_to, Some(Duration::from_millis(4500)));
        assert!(player.paused);
        assert_eq!(player.speed, 2.0);
    }
}

#[cfg(test)]
mod tsunami_ui;
