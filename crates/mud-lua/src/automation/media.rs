//! A profile owns playback state. Only the bytes of selected tracks are
//! shared with the HTTP bridge. Never pass client-supplied paths to disk.
pub(super) mod null_audio;
mod spatial;
mod wildcard;
use super::{raise_event, ItemId, SharedAutomation};
use crate::{ret, warn, Args, Registrar, Ret};
use mlua::{IntoLuaMulti, Lua, LuaSerdeExt, Value};
use serde::{Deserialize, Serialize};
use spatial::{Direction, Placement};
use std::{
    collections::BTreeMap,
    io::Read,
    path::{Path, PathBuf},
    sync::Arc,
};

#[derive(Default, Deserialize, Clone)]
#[serde(default)]
struct Options {
    name: String,
    key: String,
    tag: String,
    url: String,
    stream: bool,
    #[serde(skip)]
    msp: bool,
    volume: Option<i32>,
    #[serde(skip)]
    placement: Placement,
    #[serde(skip)]
    duration: u32,
    priority: i32,
    loops: i32,
    start: u32,
    finish: u32,
    fadein: u32,
    fadeout: u32,
    #[serde(rename = "continue")]
    resume: Option<bool>,
}

#[derive(Clone, Copy, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
enum Kind {
    Sound,
    Music,
    Video,
}

#[derive(Clone, Serialize)]
pub struct Track {
    id: u64,
    #[serde(skip)]
    name: String,
    key: String,
    #[serde(skip)]
    tag: String,
    kind: Kind,
    volume: i32,
    volume_duration: u32,
    pan: Option<i32>,
    pan_duration: u32,
    #[serde(skip)]
    placement: Placement,
    #[serde(skip)]
    priority: i32,
    loops: i32,
    start: u32,
    finish: u32,
    fadein: u32,
    fadeout: u32,
    paused: bool,
    #[serde(skip)]
    started: bool,
    #[serde(skip)]
    player: Option<null_audio::Player>,
    // The renderer needs the source to mute script and server tracks independently.
    msp: bool,
    #[serde(skip)]
    path: PathBuf,
}

#[derive(Clone)]
pub struct Clip {
    pub mime: &'static str,
    pub bytes: Arc<[u8]>,
    path: PathBuf,
}
impl Clip {
    fn path_for(&self, kind: Kind) -> Result<PathBuf, &'static str> {
        if self.mime.starts_with("video/") != (kind == Kind::Video) {
            return Err("media type does not match file");
        }
        Ok(self.path.clone())
    }
}
#[derive(Default)]
pub struct Media {
    pub home: Option<PathBuf>,
    pub tracks: BTreeMap<u64, Track>,
    clips: BTreeMap<String, Clip>,
    pub(super) triggers: BTreeMap<ItemId, String>,
    next: u64,
    facing: Direction,
    script_facing: Direction,
    pub msp_enabled: bool,
    refusal: Option<(String, PathBuf)>,
}

/// The offline audio sink is available only to explicitly opted-in test runs.
pub fn null_audio_enabled() -> bool {
    std::env::var_os("MUDLET_TEST_MODE").is_some() && std::env::var("MIST_TEST_NULL_AUDIO").as_deref() == Ok("1")
}

const LIMIT: usize = 16 * 1024 * 1024;
// Only acknowledge a missing local sound for ordinary audio basenames.
fn sound_basename(name: &str) -> bool {
    let stem = name.split('.').next().unwrap_or_default().to_ascii_uppercase();
    let device = matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL")
        || ["COM", "LPT"].iter().any(|p| {
            stem.strip_prefix(p)
                .is_some_and(|n| n.len() == 1 && n.as_bytes()[0].is_ascii_digit())
        });
    !device
        && name.len() <= 255
        && name.bytes().all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
        && !name.starts_with('.')
        && name
            .rsplit_once('.')
            .is_some_and(|(_, ext)| matches!(ext.to_ascii_lowercase().as_str(), "wav" | "ogg" | "flac" | "mp3"))
}

impl Media {
    pub(crate) fn player_counts(&self) -> (usize, usize) {
        let count = |kind| self.tracks.values().filter(|track| track.kind == kind).count();
        (count(Kind::Sound), count(Kind::Music))
    }

    pub fn stop_msp(&mut self) {
        self.tracks.retain(|_, t| !t.msp);
    }

    /// A refusal is delivered after leaving the line decoder and its UI borrows.
    /// URLs are never followed. Only ordinary non-secret paths are reported.
    fn refuse_msp(&mut self, base: &str, name: &str) {
        let base = base.strip_prefix('"').and_then(|s| s.strip_suffix('"')).unwrap_or(base);
        let Some((scheme, rest)) = base.split_once("://") else {
            return;
        };
        if !sound_basename(name)
            || !scheme.eq_ignore_ascii_case("ftp")
            || rest.is_empty()
            || rest.starts_with('/')
            || rest.contains("..")
            || !rest.bytes().all(|b| b.is_ascii_alphanumeric() || b"._-/".contains(&b))
        {
            return;
        }
        let file = self.home.clone().unwrap_or_default().join("media").join(name);
        let url = format!("{}/{}", base.trim_end_matches('/'), name);
        self.refusal = Some((url, file));
    }

    /// Mudlet cTelnet::setMSPVariables. A complete directive is consumed
    /// even if its local file is missing or game audio has been muted.
    pub fn receive_msp(&mut self, text: &str, muted: bool) -> bool {
        let Some(text) = text.trim_end_matches(['\r', '\n']).strip_suffix(')') else {
            return false;
        };
        let (kind, body) = if let Some(body) = text.strip_prefix("!!SOUND(") {
            (Kind::Sound, body)
        } else if let Some(body) = text.strip_prefix("!!MUSIC(") {
            (Kind::Music, body)
        } else {
            return false;
        };
        if !self.msp_enabled || body.len() > 4096 || body.contains(['(', ')']) {
            return false;
        }
        let mut words = body.split_ascii_whitespace();
        let Some(name) = words.next() else { return false };
        if name == "Off" {
            self.tracks.retain(|_, t| !t.msp || t.kind != kind);
            return true;
        }
        let mut options = Options {
            volume: Some(100),
            loops: 1,
            msp: true,
            ..Default::default()
        };
        let mut base = None;
        for arg in words {
            let Some((key, value)) = arg.split_once('=') else {
                return false;
            };
            let number = value.parse::<i32>().unwrap_or_default();
            match key {
                "V" => options.volume = Some(number),
                "L" => options.loops = if number == -1 || number > 0 { number } else { 1 },
                "P" => options.priority = number.clamp(1, 100),
                "C" => options.resume = Some(number != 0),
                "T" if value.len() <= 256 => options.tag = value.to_ascii_lowercase(),
                "U" => base = Some(value),
                _ => return false,
            }
        }
        if !muted {
            let result = if let Some(path) = self.home.as_deref().and_then(|home| wildcard::resolve(home, name)) {
                options.name = path;
                if options.volume == Some(0) {
                    self.load(&options.name, kind, true).map(|_| ())
                } else {
                    self.play(options, kind)
                }
            } else if self.home.is_none() {
                Err("media requires a graphical console")
            } else {
                return true;
            };
            if let (Some(url), Err("media requires a graphical console" | "media file missing")) = (base, result) {
                self.refuse_msp(url, name);
            }
        }
        true
    }

    fn load(&mut self, name: &str, kind: Kind, msp: bool) -> Result<PathBuf, &'static str> {
        let root = self
            .home
            .as_ref()
            .ok_or("media requires a graphical console")?
            .canonicalize()
            .map_err(|_| "profile directory missing")?;
        if let Some(c) = self.clips.get(name) {
            if msp && !c.path.starts_with(root.join("media")) {
                return Err("expected media directory");
            }
            return c.path_for(kind);
        }
        let path = root.join("media").join(name).canonicalize().map_err(|e| {
            if e.kind() == std::io::ErrorKind::NotFound {
                "media file missing"
            } else {
                "cannot resolve media file"
            }
        })?;
        if !path.starts_with(&root) || (msp && !path.starts_with(root.join("media"))) || !path.is_file() {
            return Err("expected a regular media file inside this profile");
        }
        if self.clips.len() >= 128 {
            return Err("media cache full");
        }
        let mut bytes = Vec::new();
        std::fs::File::open(&path)
            .and_then(|file| file.take(LIMIT as u64 + 1).read_to_end(&mut bytes))
            .map_err(|_| "cannot read media")?;
        if bytes.len() > LIMIT || self.clips.values().map(|c| c.bytes.len()).sum::<usize>() + bytes.len() > 4 * LIMIT {
            return Err("16 MiB track or 64 MiB cache limit exceeded");
        }
        let mime = match bytes.as_slice() {
            [b'R', b'I', b'F', b'F', _, _, _, _, b'W', b'A', b'V', b'E', ..] => "audio/wav",
            [b'O', b'g', b'g', b'S', ..] => "audio/ogg",
            [b'I', b'D', b'3', ..] | [255, 224..=255, ..] => "audio/mpeg",
            [b'f', b'L', b'a', b'C', ..] => "audio/flac",
            [0x1a, 0x45, 0xdf, 0xa3, ..] if bytes.windows(4).take(256).any(|tag| tag == b"webm") => "video/webm",
            [_, _, _, _, b'f', b't', b'y', b'p', brand @ ..]
                if matches!(
                    brand.get(..4),
                    Some(b"isom" | b"iso2" | b"mp41" | b"mp42" | b"avc1" | b"dash")
                ) =>
            {
                "video/mp4"
            }
            _ => return Err("unrecognized local media format"),
        };
        let clip = Clip {
            mime,
            bytes: bytes.into(),
            path,
        };
        let path = clip.path_for(kind)?;
        self.clips.insert(name.into(), clip);
        Ok(path)
    }
    pub fn active(&self) -> BTreeMap<u64, Clip> {
        self.tracks
            .iter()
            .filter_map(|(&id, t)| Some((id, self.clips.get(&t.name)?.clone())))
            .collect()
    }
    fn play(&mut self, o: Options, kind: Kind) -> Result<(), &'static str> {
        if o.loops < -1 || (o.finish != 0 && o.finish <= o.start) {
            return Err("invalid loops or playback range");
        }
        let path = match self.load(&o.name, kind, o.msp) {
            Err("media requires a graphical console" | "media file missing")
                if !o.msp && kind == Kind::Sound && sound_basename(&o.name) =>
            {
                return Ok(())
            }
            other => other?,
        };
        if o.resume.unwrap_or(true) {
            if let Some(track) = self.tracks.values_mut().find(|t| {
                t.kind == kind
                    && t.msp == o.msp
                    && (kind != Kind::Sound || t.paused)
                    && t.name == o.name
                    && (o.key.is_empty() || o.key == t.key)
            }) {
                track.paused = false;
                if let Some(v) = o.volume {
                    track.volume = v.clamp(0, 100);
                    track.volume_duration = 0;
                }
                track.place(o.placement, self.facing, 0);
                return Ok(());
            }
        }
        if kind == Kind::Sound
            && o.priority > 0
            && self
                .tracks
                .values()
                .any(|t| t.kind == Kind::Sound && t.priority > o.priority && !t.paused)
        {
            return Ok(());
        }
        self.tracks
            .retain(|_, t| t.kind != kind || (kind != Kind::Music && (o.key.is_empty() || t.key != o.key)));
        if self.tracks.len() >= 32 {
            return Err("too many simultaneous tracks");
        }
        self.next += 1;
        self.tracks.insert(
            self.next,
            Track {
                id: self.next,
                kind,
                name: o.name,
                path,
                volume: o.volume.unwrap_or(50).clamp(0, 100),
                volume_duration: 0,
                placement: o.placement,
                pan: o.placement.pan(self.facing),
                pan_duration: 0,
                loops: o.loops,
                priority: o.priority,
                key: o.key,
                tag: o.tag,
                start: o.start,
                finish: o.finish,
                fadein: o.fadein,
                fadeout: o.fadeout,
                paused: false,
                started: false,
                player: None,
                msp: o.msp,
            },
        );
        Ok(())
    }
    pub fn set_trigger_sound(&mut self, id: ItemId, name: String) {
        self.triggers.insert(id, name);
    }
    pub(super) fn trigger(&mut self, id: ItemId) {
        if let Some(name) = self.triggers.get(&id) {
            let _ = self.play(
                Options {
                    name: name.clone(),
                    volume: Some(100),
                    ..Default::default()
                },
                Kind::Sound,
            );
        }
    }
}

// Keep positional overloads and option tables on the same validation path.
// Nil holes in a positional call do not shift subsequent arguments.
fn ordered_options(lua: &Lua, a: &Args) -> Result<mlua::Table, crate::ApiError> {
    let fields: &[&str] = match a.func() {
        "playSoundFile" | "playMusicFile" => &[
            "name",
            "volume",
            "fadein",
            "fadeout",
            "start",
            "loops",
            "key",
            "tag",
            if a.func() == "playSoundFile" {
                "priority"
            } else {
                "continue"
            },
            "url",
            "finish",
        ],
        "loadMusicFile" | "loadSoundFile" => &["name", "url"],
        "getPlayingSounds" => &["name", "key", "tag", "priority"],
        "getPlayingMusic" => &["name", "key", "tag"],
        "stopSounds" => &["name", "key", "tag", "priority", "fadeaway", "fadeout"],
        "stopMusic" => &["name", "key", "tag", "fadeaway", "fadeout"],
        _ => &[],
    };
    let table = lua.create_table()?;
    for (i, key) in fields.iter().enumerate() {
        if let Some(value) = a.get(i + 1).filter(|v| !v.is_nil()) {
            option_value(lua, a, &table, key, value.clone(), Some(i + 1))?;
        }
    }
    Ok(table)
}

fn option_value(
    lua: &Lua,
    a: &Args,
    table: &mlua::Table,
    key: &str,
    value: Value,
    pos: Option<usize>,
) -> Result<(), crate::ApiError> {
    let func = a.func();
    let sound = func.contains("Sound");
    let play = func.starts_with("play");
    let update = func.starts_with("update");
    let stop = func.starts_with("stop");
    let invalid = |expected: &str| match pos {
        Some(index) => a.type_error(index, key, expected, false),
        None => a.raise(format!(
            "value for {key} as {expected} expected, got {}!",
            crate::args::type_name(&value)
        )),
    };
    match key {
        "caption" if !play || func == "playVideoFile" => {}
        "name" | "url" | "key" | "tag" | "caption" => {
            let text = lua.coerce_string(value.clone())?.ok_or_else(|| invalid("string"))?;
            table.raw_set(key, text)?;
        }
        "continue" if !play || sound => {}
        "fadeaway" if !stop => {}
        "close" if func != "playVideoFile" => {}
        "continue" | "stream" | "close" | "fadeaway" => {
            if !matches!(value, Value::Boolean(_)) {
                return Err(invalid("boolean"));
            }
            table.raw_set(key, value)?;
        }
        "direction" if sound && (play || update) => table.raw_set(key, value)?,
        "pan" if sound && (play || update) => {
            let number = lua.coerce_number(value.clone())?.ok_or_else(|| invalid("number"))?;
            table.raw_set(key, number)?;
        }
        "volume" | "priority" | "loops" | "fadein" | "fadeout" | "start" | "finish" | "duration" => {
            let used = match key {
                "volume" => play || update,
                "priority" => sound && !update,
                "duration" => update,
                "fadeout" => play || stop,
                _ => play,
            };
            if !used {
                return Ok(());
            }
            let n = lua.coerce_number(value.clone())?.ok_or_else(|| invalid("number"))?;
            if !n.is_finite()
                || (!(i32::MIN as f64..=i32::MAX as f64).contains(&n))
                || (n < 0. && matches!(key, "fadein" | "fadeout" | "start" | "finish" | "duration"))
            {
                return Err(a.raise(format!("bad argument range for {key}")));
            }
            let n = match (key, n as i32) {
                ("priority", value) if play => value.clamp(1, 100),
                ("loops", value) if value < -1 || value == 0 => 1,
                (_, value) => value,
            };
            table.raw_set(key, n)?;
        }
        _ => {}
    }
    Ok(())
}

fn api(lua: &Lua, shared: &SharedAutomation, a: &Args) -> Ret {
    let mut state = shared
        .try_borrow_mut()
        .map_err(|_| mlua::Error::runtime("media is in use"))?;
    let media = &mut state.media;
    let func = a.func();
    if func.ends_with("MediaListener") {
        return media.listener(lua, a);
    }
    if func == "purgeMediaCache" {
        media
            .clips
            .retain(|name, _| media.tracks.values().any(|t| t.name == *name));
        return ret(lua, true);
    }
    let kind = if func.contains("Music") {
        Kind::Music
    } else if func.contains("Video") {
        Kind::Video
    } else {
        Kind::Sound
    };
    let play = func.starts_with("play");
    let load = func.starts_with("load");
    let update = func.starts_with("update");
    if (play || load) && a.is_empty() {
        return Err(a.raise("need at least one argument"));
    }
    let table_form = a.raw_table(1).is_some();
    let table = if table_form
        || update
        || (!a.is_empty() && (kind == Kind::Video || func.starts_with("pause") || func.starts_with("getPaused")))
    {
        spatial::options_table(lua, a)?
    } else {
        ordered_options(lua, a)?
    };
    let mut opts = lua.from_value::<Options>(Value::Table(table.clone()))?;
    if kind == Kind::Sound && (play || update) {
        opts.placement = Placement::parse(lua, func, &table)?;
    }
    if update {
        opts.duration = table.raw_get::<Option<u32>>("duration")?.unwrap_or_default();
    }
    if (play || load) && opts.name.is_empty() {
        if table_form {
            return Err(a.raise("missing name (add name = \"file to play\")"));
        }
        return warn(lua, "missing argument 1 (file to play)");
    }
    if opts.name.len() > 4096 || opts.key.len() > 256 || opts.tag.len() > 256 {
        return warn(lua, "media identifier too long");
    }
    if !opts.url.is_empty() || opts.stream {
        // Mirror the refusal event for a script's unsupported scheme.
        // Never start a download or expose credentials to other handlers.
        if (play || load)
            && !opts.stream
            && opts.url.len() <= 4096
            && opts.url.split_once("://").is_some_and(|(scheme, host)| {
                !scheme.is_empty()
                    && scheme.bytes().all(|c| c.is_ascii_alphabetic())
                    && !host.is_empty()
                    && !scheme.eq_ignore_ascii_case("http")
                    && !scheme.eq_ignore_ascii_case("https")
            })
            && !opts.url.contains(['@', '?', '#'])
            && !opts.url.contains(char::is_control)
            && !opts.name.contains(['/', '\\', ':', '@', '?', '#'])
            && !opts.name.contains(char::is_control)
            && !matches!(opts.name.as_str(), "." | "..")
        {
            let url = format!("{}/{}", opts.url.trim_end_matches('/'), opts.name);
            let file = media.home.clone().unwrap_or_default().join("media").join(&opts.name);
            drop(state);
            let args = (
                "media URLs require http or https",
                mud_core::script_path(&file),
                url,
                Value::Nil,
                Value::Nil,
                Value::Nil,
            )
                .into_lua_multi(lua)?;
            raise_event(lua, shared, "sysDownloadError", &args);
            return ret(lua, true);
        }
        return warn(lua, "remote media is unavailable");
    }
    if play || load {
        let result = if play {
            if kind == Kind::Video && opts.key.is_empty() {
                return warn(lua, "video requires a label or miniconsole key");
            }
            media.play(opts, kind)
        } else {
            media.load(&opts.name, kind, false).map(|_| ())
        };
        return match result {
            Ok(()) => ret(lua, true),
            Err(e) => warn(lua, e),
        };
    }
    let matches = |t: &Track| {
        t.kind == kind
            && (opts.name.is_empty() || t.name == opts.name)
            && (opts.key.is_empty() || t.key == opts.key)
            && (opts.tag.is_empty() || t.tag == opts.tag)
            && (opts.priority == 0 || t.priority <= opts.priority)
    };
    if func.starts_with("get") {
        let rows = lua.create_table()?;
        for t in media
            .tracks
            .values()
            .filter(|t| matches(t) && t.paused == func.contains("Paused"))
        {
            let row = lua.create_table()?;
            row.raw_set("name", t.name.as_str())?;
            row.raw_set("key", t.key.as_str())?;
            row.raw_set("tag", t.tag.as_str())?;
            row.raw_set("volume", t.volume)?;
            row.raw_set("priority", t.priority)?;
            row.raw_set("pan", t.placement.pan)?;
            if let Some(direction) = t.placement.direction {
                direction.write(&row, "direction")?;
            }
            rows.raw_push(row)?;
        }
        return ret(lua, rows);
    }
    if func.starts_with("stop") {
        media.tracks.retain(|_, t| !matches(t));
    } else if func.starts_with("pause") {
        for track in media.tracks.values_mut().filter(|t| matches(t)) {
            track.paused = true;
        }
    } else {
        if opts.name.is_empty() && opts.key.is_empty() && opts.tag.is_empty() {
            return warn(
                lua,
                if kind == Kind::Music {
                    "no key, name or tag to choose the music to update by"
                } else {
                    "no key, name or tag to choose the sounds to update by"
                },
            );
        }
        if kind == Kind::Music && opts.volume.is_none() {
            return warn(lua, "nothing to change (give a volume)");
        }
        for track in media.tracks.values_mut().filter(|t| matches(t)) {
            if let Some(volume) = opts.volume {
                track.volume = volume.clamp(0, 100);
                track.volume_duration = opts.duration;
            }
            track.place(opts.placement, media.facing, opts.duration);
        }
    }
    ret(lua, true)
}

pub fn report_msp_refusal(lua: &Lua, shared: &SharedAutomation, hidden: bool) -> mlua::Result<()> {
    let refusal = shared.borrow_mut().media.refusal.take();
    if hidden {
        return Ok(());
    }
    if let Some((url, path)) = refusal {
        let reason = format!("media URLs require http or https: \"{url}\"");
        let args = (
            reason,
            mud_core::script_path(&path),
            url,
            Value::Nil,
            Value::Nil,
            Value::Nil,
        )
            .into_lua_multi(lua)?;
        raise_event(lua, shared, "sysDownloadError", &args);
    }
    Ok(())
}

pub fn report(lua: &Lua, s: &SharedAutomation, id: u64, status: &str) {
    let mut state = s.borrow_mut();
    let media = &mut state.media;
    let track = if status == "start" {
        let Some(t) = media.tracks.get_mut(&id) else { return };
        if t.started || t.paused {
            return;
        }
        t.started = true;
        t.clone()
    } else {
        let Some(t) = media.tracks.remove(&id) else { return };
        t
    };
    drop(state);
    let event = match status {
        "start" => "sysMediaStarted",
        "end" => "sysMediaFinished",
        _ => "sysMediaError",
    };
    let name = Path::new(&track.name).file_name().unwrap_or_default().to_string_lossy();
    if let Ok(args) = (
        name.as_ref(),
        mud_core::script_path(&track.path),
        match track.kind {
            Kind::Music => "music",
            Kind::Sound => "sound",
            Kind::Video => "video",
        },
        track.key,
        track.tag,
    )
        .into_lua_multi(lua)
    {
        raise_event(lua, s, event, &args);
    }
}

pub(super) fn register(lua: &Lua, shared: &SharedAutomation) -> mlua::Result<()> {
    let r = Registrar::new(lua)?;
    for name in [
        "getMediaListener",
        "setMediaListener",
        "loadSoundFile",
        "loadMusicFile",
        "loadVideoFile",
        "playVideoFile",
        "pauseVideos",
        "stopVideos",
        "getPlayingVideos",
        "getPausedVideos",
        "playSoundFile",
        "playMusicFile",
        "getPlayingSounds",
        "getPlayingMusic",
        "getPausedSounds",
        "getPausedMusic",
        "pauseSounds",
        "pauseMusic",
        "stopSounds",
        "stopMusic",
        "updateMusic",
        "updateSounds",
        "purgeMediaCache",
    ] {
        r.add_shared(name, shared, api)?;
    }
    Ok(())
}
