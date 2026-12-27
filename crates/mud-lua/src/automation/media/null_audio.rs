//! Opt-in event pump backend for local PCM fixtures. Like ui/media.ts,
//! report one start and one final end, including for a looped track.
//! No device, browser, remote resource or synthesized audio is involved.
use super::{report, Kind, SharedAutomation, Track};
use mlua::Lua;
use std::{
    io::{self, Write},
    time::{Duration, Instant},
};

#[derive(Clone)]
pub(super) struct Player {
    first: usize,
    end: usize,
    cursor: usize,
    rate: u32,
    passes: i32,
    since: Instant,
}

// Canonical RIFF/WAVE, unsigned 8-bit mono PCM. A RIFF signature alone
// is insufficient: reject truncated, compressed and inconsistent data.
fn player(bytes: &[u8], track: &Track, now: Instant) -> Option<Player> {
    let header = bytes.get(..44)?;
    let u32_at = |i: usize| u32::from_le_bytes(header[i..i + 4].try_into().unwrap());
    let rate = u32_at(24);
    let frames = u32_at(40) as usize;
    if &header[..4] != b"RIFF"
        || u32_at(4) as usize != bytes.len() - 8
        || &header[8..24] != b"WAVEfmt \x10\0\0\0\x01\0\x01\0"
        || !(1..=192000).contains(&rate)
        || u32_at(28) != rate
        || &header[32..40] != b"\x01\0\x08\0data"
        || frames != bytes.len() - 44
    {
        return None;
    }
    let frame = |ms: u32| (u64::from(ms) * u64::from(rate) / 1000).min(frames as u64) as usize;
    let first = frame(track.start);
    let end = if track.finish == 0 { frames } else { frame(track.finish) };
    (first < end).then_some(Player {
        first,
        end,
        cursor: first,
        rate,
        passes: track.loops,
        since: now,
    })
}

impl Player {
    fn drain(&mut self, pcm: &[u8], now: Instant) -> bool {
        let frames = (now.duration_since(self.since).as_nanos() * u128::from(self.rate) / 1_000_000_000)
            .min((self.end - self.cursor) as u128) as usize;
        io::sink().write_all(&pcm[self.cursor..self.cursor + frames]).unwrap();
        self.cursor += frames;
        self.since += Duration::from_secs_f64(frames as f64 / f64::from(self.rate));
        if self.cursor < self.end {
            return false;
        }
        if self.passes == -1 || self.passes > 1 {
            if self.passes > 1 {
                self.passes -= 1;
            }
            self.cursor = self.first;
            self.since = now;
            return false;
        }
        true
    }
}

pub(in crate::automation) fn tick(lua: &Lua, shared: &SharedAutomation) -> Option<Duration> {
    let now = Instant::now();
    let mut events = Vec::new();
    let mut active = false;
    {
        let media = &mut shared.borrow_mut().media;
        for (&id, track) in &mut media.tracks {
            if track.kind == Kind::Video {
                continue;
            }
            if track.paused {
                if let Some(p) = &mut track.player {
                    p.since = now;
                }
                continue;
            }
            let Some(clip) = media.clips.get(&track.name) else {
                continue;
            };
            active = true;
            if let Some(p) = &mut track.player {
                if p.drain(&clip.bytes[44..], now) {
                    events.push((id, "end"));
                }
            } else {
                track.player = player(&clip.bytes, track, now);
                events.push((id, if track.player.is_some() { "start" } else { "error" }));
            }
        }
    }
    // Lua handlers may stop, replace or recursively pump the tracks.
    for (id, status) in events {
        report(lua, shared, id, status);
    }
    active.then_some(Duration::from_millis(5))
}
