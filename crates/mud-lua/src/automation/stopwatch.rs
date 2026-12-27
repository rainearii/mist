// Ported from Mudlet src/Host.cpp (stopwatch functions) at e78d575.
// Copyright (C) 2008-2013 by Heiko Koehn, 2014 by Ahmed Charles, 2015-2026 by
// Stephen Lyons, 2016 by Ian Adkins, 2018 by Huadong Qi, 2023-2025 by Lecker
// Kebap. GPL-2.0-or-later upstream; this port GPL-3.0-or-later.

//! Mudlet Host::stopWatch. Elapsed time is signed and has millisecond precision.
//! Use the profile's monotonic clock while live and UTC only across restarts.
use super::*;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::time::{SystemTime, UNIX_EPOCH};

const LIMIT: i64 = 1_000_000_000_000_000;

pub(super) type Watches = BTreeMap<i32, Watch>;

pub(super) struct Watch {
    name: String,
    persistent: bool,
    // None distinguishes a reset watch from a stopped one showing zero.
    base: Option<i64>,
    started: Option<Duration>,
}

impl Watch {
    fn elapsed(&self, now: Duration) -> i64 {
        let delta = self
            .started
            .map_or(0, |start| now.saturating_sub(start).as_millis() as i128);
        (self.base.unwrap_or_default() as i128 + delta).clamp(-i128::from(LIMIT), i128::from(LIMIT)) as i64
    }
}

fn named(watches: &Watches, name: &str) -> Option<i32> {
    watches.iter().find_map(|(&id, w)| (w.name == name).then_some(id))
}

pub(super) fn create(lua: &Lua, s: &mut Automation, a: &Args) -> Ret {
    let (name, mut start) = match a.get(1) {
        Some(Value::String(name)) => (name.to_string_lossy(), false),
        Some(Value::Boolean(value)) => (String::new(), *value),
        None | Some(Value::Nil) => (String::new(), true),
        _ => {
            return Err(a.raise(format!(
                "bad argument #1 type (name as string or autostart as boolean are optional, got {}!)",
                a.type_name(1)
            )))
        }
    };
    if a.len() > 1 {
        start = a.boolean_optional(2, "autostart")?;
    }
    if !name.is_empty() {
        if let Some(id) = named(&s.watches, &name) {
            return warn(lua, format!("stopwatch with id {id} called '{name}' already exists"));
        }
    }
    let mut id = 1;
    for &key in s.watches.keys() {
        if key != id {
            break;
        }
        id += 1;
    }
    let now = s.now();
    s.watches.insert(
        id,
        Watch {
            name,
            persistent: false,
            base: start.then_some(0),
            started: start.then_some(now),
        },
    );
    ret(lua, id)
}

fn parts(lua: &Lua, ms: i64, decimal: bool) -> mlua::Result<mlua::Table> {
    let t = lua.create_table()?;
    let magnitude = ms.abs();
    t.raw_set("negative", ms < 0)?;
    t.raw_set("days", magnitude / 86_400_000)?;
    t.raw_set("hours", magnitude / 3_600_000 % 24)?;
    t.raw_set("minutes", magnitude / 60_000 % 60)?;
    t.raw_set("seconds", magnitude / 1000 % 60)?;
    t.raw_set("milliSeconds", magnitude % 1000)?;
    if decimal {
        t.raw_set("decimalSeconds", ms as f64 / 1000.)?;
    }
    Ok(t)
}

pub(super) fn list(lua: &Lua, s: &mut Automation, _: &Args) -> Ret {
    let result = lua.create_table()?;
    let now = s.now();
    for (&id, w) in &s.watches {
        let t = lua.create_table()?;
        t.raw_set("name", w.name.as_str())?;
        t.raw_set("isRunning", w.started.is_some())?;
        t.raw_set("isPersistent", w.persistent)?;
        t.raw_set("elapsedTime", parts(lua, w.elapsed(now), true)?)?;
        result.raw_set(id, t)?;
    }
    ret(lua, result)
}

/// The first argument is overloaded by Lua type. Numeric strings are names.
/// Only a numeric ID gives startStopWatch its legacy restart-by-default behavior.
pub(super) fn operation(lua: &Lua, s: &mut Automation, a: &Args) -> Ret {
    let numeric = a.raw_number(1);
    let id = if let Some(n) = numeric {
        n as i32
    } else if let Some(name) = a.raw_string(1) {
        match named(&s.watches, &name) {
            Some(id) => id,
            None if name.is_empty() => return warn(lua, "no unnamed stopwatches found"),
            None => return warn(lua, format!("stopwatch with name '{name}' not found")),
        }
    } else {
        let label = match a.func() {
            "deleteStopWatch" => "stopwatch name",
            "setStopWatchName" => "current name",
            _ => "name",
        };
        return Err(a.type_error(1, "stopwatchID", &format!("number or {label} as string"), false));
    };
    let now = s.now();
    let Some(w) = s.watches.get_mut(&id) else {
        let label = match a.func() {
            "getStopWatchTime" | "deleteStopWatch" | "adjustStopWatch" | "setStopWatchPersistence" => "ID",
            _ => "id",
        };
        return warn(lua, format!("stopwatch with {label} {id} not found"));
    };
    let description = || {
        if numeric.is_some() {
            format!("stopwatch with id {id}")
        } else if w.name.is_empty() && a.func() == "resetStopWatch" {
            format!("the first unnamed stopwatch (id:{id})")
        } else {
            format!("stopwatch with name '{}' (id:{id})", w.name)
        }
    };
    let ms = w.elapsed(now);
    let persistent = w.persistent;
    match a.func() {
        "getStopWatchBrokenDownTime" => return ret(lua, parts(lua, ms, false)?),
        "getStopWatchTime" => return ret(lua, ms as f64 / 1000.),
        "deleteStopWatch" => {
            s.watches.remove(&id);
        }
        "adjustStopWatch" => {
            let seconds = a.number(2, "modification in seconds")?;
            let delta = (seconds * 1000.).round();
            if !(-(LIMIT as f64)..=LIMIT as f64).contains(&delta) {
                return warn(lua,format!("modification in seconds must be a finite number from -1000000000000 to 1000000000000, got {seconds}"));
            }
            w.base = Some((ms + delta as i64).clamp(-LIMIT, LIMIT));
            w.started = w.started.map(|_| now);
        }
        "startStopWatch" => {
            let restart = numeric.is_some()
                && (a.len() == 1 || a.boolean_optional(2, "automatic reset and restart with a numeric stopwatchID")?);
            if !restart && w.started.is_some() {
                return warn(lua, format!("{} was already running", description()));
            }
            w.base = Some(if restart { 0 } else { ms });
            w.started = Some(now);
        }
        "resetStopWatch" => {
            if w.base.is_none() {
                return warn(lua, format!("{} was already reset", description()));
            }
            w.started = w.started.map(|_| now);
            w.base = w.started.map(|_| 0);
        }
        "stopStopWatch" => {
            if w.started.is_none() {
                return warn(lua, format!("{} was already stopped", description()));
            }
            w.started = None;
            w.base = Some(ms);
            s.named_changed |= persistent;
            return ret(lua, ms as f64 / 1000.);
        }
        "setStopWatchName" => {
            let name = a.string(2, "stopwatch new name")?;
            if !name.is_empty() {
                if let Some(other) = named(&s.watches, &name).filter(|&other| other != id) {
                    return warn(
                        lua,
                        format!("the name '{name}' is already in use for another stopwatch (id:{other})"),
                    );
                }
            }
            s.watches.get_mut(&id).unwrap().name = name;
        }
        "setStopWatchPersistence" => {
            w.persistent = a.boolean(2, "persistence")?;
            s.named_changed |= w.persistent;
        }
        _ => unreachable!(),
    }
    s.named_changed |= persistent;
    ret(lua, true)
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Saved {
    id: i32,
    name: String,
    elapsed_ms: Option<i64>,
    // A running stopwatch includes time spent outside the client.
    saved_at_ms: Option<u64>,
}

fn utc_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}

pub(super) fn export(state: &Automation) -> Vec<Saved> {
    let now = state.now();
    let utc = utc_ms();
    state
        .watches
        .iter()
        .filter(|(_, w)| w.persistent)
        .map(|(&id, w)| Saved {
            id,
            name: w.name.clone(),
            elapsed_ms: w.base.map(|_| w.elapsed(now)),
            saved_at_ms: w.started.map(|_| utc),
        })
        .collect()
}

pub(super) fn prepare(state: &Automation, saved: Vec<Saved>) -> mlua::Result<Watches> {
    let mut names: HashSet<_> = state.watches.values().map(|w| w.name.clone()).collect();
    let now = state.now();
    let utc = utc_ms();
    let mut watches = Watches::new();
    for entry in saved {
        if entry.id <= 0
            || state.watches.contains_key(&entry.id)
            || watches.contains_key(&entry.id)
            || (!entry.name.is_empty() && !names.insert(entry.name.clone()))
            || entry.elapsed_ms.is_some_and(|ms| !(-LIMIT..=LIMIT).contains(&ms))
            || (entry.saved_at_ms.is_some() && entry.elapsed_ms.is_none())
        {
            return Err(mlua::Error::runtime("invalid or duplicate saved stopwatch"));
        }
        let offline = entry.saved_at_ms.map_or(0, |stamp| utc.saturating_sub(stamp));
        let base = entry
            .elapsed_ms
            .map(|ms| (i128::from(ms) + i128::from(offline)).min(i128::from(LIMIT)) as i64);
        watches.insert(
            entry.id,
            Watch {
                name: entry.name,
                persistent: true,
                base,
                started: entry.saved_at_ms.map(|_| now),
            },
        );
    }
    Ok(watches)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    fn setup() -> (Lua, SharedAutomation, Rc<Cell<Duration>>) {
        let lua = Lua::new();
        let clock = Rc::new(Cell::new(Duration::ZERO));
        let now = clock.clone();
        let state = Rc::new(RefCell::new(Automation::with_clock(move || now.get())));
        register(&lua, &state).unwrap();
        (lua, state, clock)
    }

    #[test]
    fn start_modes_resets_and_split_times() {
        let (lua, _, clock) = setup();
        lua.load(
            r#"
            id=createStopWatch("Lap")
            assert(not resetStopWatch(id) and not stopStopWatch(id))
            assert(startStopWatch("Lap") and not startStopWatch("Lap"))
            createStopWatch()
        "#,
        )
        .exec()
        .unwrap();
        clock.set(Duration::from_millis(1234));
        lua.load(
            r#"
            assert(stopStopWatch("Lap")==1.234 and not stopStopWatch(id))
            assert(resetStopWatch(2) and getStopWatches()[2].isRunning)
        "#,
        )
        .exec()
        .unwrap();
        clock.set(Duration::from_millis(2234));
        lua.load(
            r#"
            assert(getStopWatchTime(2)==1 and getStopWatchTime(id)==1.234)
            assert(startStopWatch(id,false) and getStopWatchTime(id)==1.234)
            assert(startStopWatch(id) and getStopWatchTime(id)==0)
            assert(adjustStopWatch("Lap",-93784.005))
            local t=getStopWatchBrokenDownTime(id)
            assert(t.negative and t.days==1 and t.hours==2 and t.minutes==3 and t.seconds==4)
            assert(t.milliSeconds==5 and t.decimalSeconds==nil)
            assert(getStopWatches()[id].elapsedTime.decimalSeconds==-93784.005)
            assert(not adjustStopWatch(id, math.huge) and not adjustStopWatch(id,0/0))
            assert(adjustStopWatch(id,-1e12) and getStopWatchTime(id)==-1e12)
        "#,
        )
        .exec()
        .unwrap();
    }

    #[test]
    fn names_and_first_free_id() {
        let (lua, _, _) = setup();
        lua.load(
            r#"
            assert(createStopWatch(false)==1 and createStopWatch(nil,false)==2)
            assert(createStopWatch("1",true)==3 and not createStopWatch("1"))
            assert(getStopWatches()[3].isRunning and getStopWatches()[3].name=="1")
            assert(not setStopWatchName("", "1") and setStopWatchName("", "First"))
            assert(setStopWatchName("1","") and deleteStopWatch(""))
            assert(getStopWatches()[2]==nil and getStopWatches()[3])
            assert(createStopWatch()==2)
            assert(not pcall(createStopWatch,5) and not pcall(getStopWatchTime,false))
            local ok,msg=getStopWatchTime(17)
            assert(ok==nil and msg=="stopwatch with ID 17 not found")
        "#,
        )
        .exec()
        .unwrap();
    }

    #[test]
    fn only_persistent_watches_return_with_ids_and_offline_elapsed_time() {
        let (lua, state, clock) = setup();
        lua.load(
            r#"
            createStopWatch()
            createStopWatch("paused")
            createStopWatch("live",true)
            adjustStopWatch(2,-0.0005)
        "#,
        )
        .exec()
        .unwrap();
        assert!(!state.borrow_mut().take_named_change());
        lua.load("assert(setStopWatchPersistence(2,true) and setStopWatchPersistence('live',true))")
            .exec()
            .unwrap();
        assert!(state.borrow_mut().take_named_change());
        clock.set(Duration::from_secs(2));
        let mut saved: serde_json::Value = serde_json::from_slice(&state.borrow().export_named().unwrap()).unwrap();
        saved["stopwatches"][1]["saved_at_ms"] = (utc_ms() - 4000).into();
        let bytes = serde_json::to_vec(&saved).unwrap();
        let (lua, state, _) = setup();
        state.borrow_mut().import_named(&lua, &bytes).unwrap();
        lua.load(
            r#"
            local watches=getStopWatches()
            assert(not watches[1] and watches[2].isPersistent and not watches[2].isRunning)
            assert(getStopWatchTime("paused")==-0.001 and getStopWatchTime("live")>=6)
            assert(watches[3].isRunning and createStopWatch()==1)
        "#,
        )
        .exec()
        .unwrap();
        assert!(state.borrow_mut().import_named(&lua, &bytes).is_err());
        lua.load("assert(setStopWatchPersistence(2,false) and deleteStopWatch('live'))")
            .exec()
            .unwrap();
        assert!(state.borrow_mut().take_named_change());
        let json: serde_json::Value = serde_json::from_slice(&state.borrow().export_named().unwrap()).unwrap();
        assert!(json.get("stopwatches").is_none());
    }
}
