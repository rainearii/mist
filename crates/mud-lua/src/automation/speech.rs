//! The profile owns the queue. A Web Speech renderer acknowledges only the
//! current utterance, so late completion after replacement cannot skip a line.
use super::{raise_event, SharedAutomation};
use crate::{ret, warn, Args, Registrar, Ret};
use mlua::{IntoLuaMulti, Lua};
use serde::Serialize;

#[derive(Serialize)]
pub struct Speech {
    pub id: u64,
    text: Option<String>,
    paused: bool,
    pitch: f64,
    rate: f64,
    volume: f64,
    voice: String,
    #[serde(skip)]
    voices: Vec<String>,
    #[serde(skip)]
    queue: Vec<String>,
    #[serde(skip)]
    started: bool,
    #[serde(skip)]
    failed: bool,
    #[serde(skip)]
    pub terminal: bool,
}

impl Default for Speech {
    fn default() -> Self {
        Self {
            id: 0,
            text: None,
            paused: false,
            pitch: 0.,
            rate: 0.,
            volume: 1.,
            voice: String::new(),
            voices: vec![],
            queue: vec![],
            started: false,
            failed: false,
            terminal: false,
        }
    }
}

impl Speech {
    fn replace(&mut self, text: Option<String>) {
        self.id += 1;
        self.text = text;
        self.started = false;
        self.paused = false;
        self.failed = false;
    }
    fn advance(&mut self) {
        let next = (!self.queue.is_empty()).then(|| self.queue.remove(0));
        self.replace(next);
    }
    fn state(&self) -> &'static str {
        if self.failed || self.terminal {
            "ttsSpeechError"
        } else if self.paused {
            "ttsSpeechPaused"
        } else if self.started {
            "ttsSpeechStarted"
        } else {
            "ttsSpeechReady"
        }
    }
    pub fn voices(&mut self, voices: Vec<String>) {
        if !voices.contains(&self.voice) {
            self.voice = voices.first().cloned().unwrap_or_default();
        }
        self.voices = voices;
    }
}

fn event(lua: &Lua, s: &SharedAutomation, name: &str, args: impl IntoLuaMulti) {
    if let Ok(args) = args.into_lua_multi(lua) {
        raise_event(lua, s, name, &args);
    }
}

pub fn report(lua: &Lua, s: &SharedAutomation, id: u64, status: &str) {
    let mut state = s.borrow_mut();
    let t = &mut state.speech;
    if t.id != id || t.text.is_none() {
        return;
    }
    match status {
        "start" if !t.started => {
            t.started = true;
            if !t.paused {
                let line = t.text.clone();
                drop(state);
                event(lua, s, "ttsSpeechStarted", line);
            }
        }
        "end" | "error" => {
            t.replace(None);
            t.failed = status == "error";
            let name = t.state();
            drop(state);
            event(lua, s, name, ());
            let mut state = s.borrow_mut();
            let t = &mut state.speech;
            if t.text.is_none() && !t.queue.is_empty() {
                t.advance();
            }
        }
        _ => {}
    }
}

pub(super) fn register(lua: &Lua, s: &SharedAutomation) -> mlua::Result<()> {
    let r = Registrar::new(lua)?;
    for name in [
        "ttsSpeak",
        "ttsQueue",
        "ttsSkip",
        "ttsClearQueue",
        "ttsPause",
        "ttsResume",
        "ttsGetState",
        "ttsGetQueue",
        "ttsGetCurrentLine",
        "ttsGetVoices",
        "ttsGetCurrentVoice",
        "ttsGetPitch",
        "ttsGetRate",
        "ttsGetVolume",
        "ttsSetPitch",
        "ttsSetRate",
        "ttsSetVolume",
        "ttsSetVoiceByIndex",
        "ttsSetVoiceByName",
    ] {
        r.add_shared(name, s, call)?;
    }
    Ok(())
}

// Other.lua is a bundled resource. Check it from the test host without
// exposing source paths or debug.getinfo(function) to profile scripts.
#[test]
fn every_speech_api_has_a_bundled_fallback() {
    let lua = Lua::new();
    let state = std::rc::Rc::new(std::cell::RefCell::new(super::Automation::new()));
    register(&lua, &state).unwrap();
    let source = include_str!("../../vendor/mudlet-lua/lua/Other.lua");
    let (_, fallback) = source.split_once("if not ttsSpeak then").unwrap();
    let (_, list) = fallback.split_once("local funcs = {").unwrap();
    let (names, _) = list.split_once('}').unwrap();
    let mut count = 0;
    for pair in lua.globals().pairs::<String, mlua::Value>() {
        let (name, value) = pair.unwrap();
        if name.starts_with("tts") && value.is_function() {
            assert!(names.contains(&format!(r#""{name}""#)), "no fallback for {name}");
            count += 1;
        }
    }
    assert!(count > 0);
}

fn call(lua: &Lua, s: &SharedAutomation, a: &Args) -> Ret {
    let mut state = s.borrow_mut();
    let t = &mut state.speech;
    match a.func() {
        "ttsGetState" => return ret(lua, t.state()),
        "ttsGetPitch" => return ret(lua, t.pitch),
        "ttsGetRate" => return ret(lua, t.rate),
        "ttsGetVolume" => return ret(lua, t.volume),
        "ttsGetVoices" => return ret(lua, lua.create_sequence_from(t.voices.iter().map(String::as_str))?),
        "ttsGetCurrentVoice" => return ret(lua, t.voice.as_str()),
        "ttsGetCurrentLine" => {
            return match &t.text {
                Some(line) => ret(lua, line.as_str()),
                None => warn(lua, "not speaking any text"),
            }
        }
        "ttsGetQueue" if a.is_empty() => {
            return ret(lua, lua.create_sequence_from(t.queue.iter().map(String::as_str))?)
        }
        "ttsGetQueue" | "ttsClearQueue" if !a.is_empty() => {
            let requested = a.int(1, "index")?;
            let index = requested.saturating_sub(1) as usize;
            if a.func() == "ttsGetQueue" {
                return match t.queue.get(index) {
                    Some(line) => ret(lua, line.as_str()),
                    None => ret(lua, false),
                };
            }
            if index >= t.queue.len() {
                return warn(
                    lua,
                    format!("index {requested} out of bounds for queue size {}", t.queue.len()),
                );
            }
            t.queue.remove(index);
        }
        "ttsClearQueue" => t.queue.clear(),
        "ttsSpeak" | "ttsQueue" => {
            let line = a.string(1, "input")?;
            if line.len() > 8192 {
                return warn(lua, "expected nonempty speech up to 8192 bytes");
            }
            let line = line.replace(['<', '>'], "").replace("&lt;", "").replace("&gt;", "");
            let line = line.trim().to_owned();
            if line.is_empty() {
                return warn(lua, "skipped empty text to speak (TTS)");
            }
            if t.terminal {
                return warn(lua, "speech requires a graphical console");
            }
            if a.func() == "ttsSpeak" {
                t.replace(Some(line));
            } else {
                if t.queue.len() >= 128 {
                    return warn(lua, "speech queue full");
                }
                let index = if a.len() > 1 {
                    a.int(2, "index")?.saturating_sub(1).max(0) as usize
                } else {
                    t.queue.len()
                };
                let index = index.min(t.queue.len());
                t.queue.insert(index, line.clone());
                drop(state);
                event(lua, s, "ttsSpeechQueued", (line, index + 1));
                let mut state = s.borrow_mut();
                let t = &mut state.speech;
                if t.text.is_none() && !t.queue.is_empty() {
                    t.advance();
                }
            }
        }
        "ttsPause" if t.text.is_some() && !t.paused => {
            t.paused = true;
            drop(state);
            event(lua, s, "ttsSpeechPaused", ());
        }
        "ttsResume" if t.paused => {
            t.paused = false;
            if t.started {
                let line = t.text.clone();
                drop(state);
                event(lua, s, "ttsSpeechStarted", line);
            }
        }
        "ttsSkip" if t.text.is_some() => {
            t.advance();
            drop(state);
            event(lua, s, "ttsSpeechReady", ());
        }
        "ttsSetPitch" | "ttsSetRate" | "ttsSetVolume" => {
            let value = a.number(1, "value")?;
            if !value.is_finite() {
                let range = match a.func() {
                    "ttsSetPitch" => "pitch as a number from -1 to 1",
                    "ttsSetRate" => "rate as a number from -1 to 1",
                    _ => "volume as a number from 0 to 1",
                };
                return warn(
                    lua,
                    format!("{range} expected, got {}", value.to_string().to_lowercase()),
                );
            }
            let (target, name, min) = match a.func() {
                "ttsSetPitch" => (&mut t.pitch, "ttsPitchChanged", -1.),
                "ttsSetRate" => (&mut t.rate, "ttsRateChanged", -1.),
                _ => (&mut t.volume, "ttsVolumeChanged", 0.),
            };
            let value = value.clamp(min, 1.);
            *target = value;
            drop(state);
            event(lua, s, name, value);
            return ret(lua, true);
        }
        "ttsSetVoiceByIndex" | "ttsSetVoiceByName" => {
            let voice = if a.func() == "ttsSetVoiceByIndex" {
                t.voices.get(a.int(1, "voice")?.saturating_sub(1) as usize).cloned()
            } else {
                let name = a.string(1, "voice")?;
                t.voices.contains(&name).then_some(name)
            };
            let Some(name) = voice else { return ret(lua, false) };
            t.voice = name.clone();
            drop(state);
            event(lua, s, "ttsVoiceChanged", name);
            return ret(lua, true);
        }
        _ => {}
    }
    ret(lua, ())
}
