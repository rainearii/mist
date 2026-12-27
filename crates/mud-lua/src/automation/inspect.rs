//! Read-only views of the same automation trees used for dispatch.
use super::*;

enum Query {
    Find(String),
    Ancestors(i32),
}

pub(super) fn query(lua: &Lua, s: &mut Automation, a: &Args) -> Ret {
    let query = if a.func() == "findItems" {
        Query::Find(a.string(1, "item name")?)
    } else {
        Query::Ancestors(a.int(1, "item ID")?)
    };
    let kind = a.string(2, "item type")?.to_ascii_lowercase();
    if let Query::Ancestors(id) = &query {
        if *id < 0 {
            return warn(
                lua,
                format!("item ID as {id} does not seem to be parseable as a positive integer"),
            );
        }
    }
    match kind.as_str() {
        "alias" => inspect(lua, a, query, &s.aliases, |item| item.data.regex.is_none()),
        "trigger" => inspect(lua, a, query, &s.triggers, |item| {
            item.data.patterns.is_empty() || s.trigger_groups.contains(&item.id)
        }),
        "timer" => inspect(lua, a, query, &s.timers.store, |item| item.data.group),
        "keybind" => inspect(lua, a, query, &s.keys, |item| item.data.code == -1),
        "script" => inspect(lua, a, query, &s.named_scripts, |item| {
            s.sources[Kind::Script as usize]
                .get(&item.id)
                .is_some_and(String::is_empty)
        }),
        "button" => inspect(lua, a, query, &s.buttons, |item| item.data.settings.group),
        _ => warn(lua, format!("item type must be {ITEM_TYPES}, got \"{kind}\"")),
    }
}

fn inspect<T>(lua: &Lua, a: &Args, query: Query, store: &Store<T>, is_group: impl Fn(&Item<T>) -> bool) -> Ret {
    let id = match query {
        Query::Ancestors(id) => id,
        Query::Find(mut name) => {
            let exact = a.len() < 3 || a.boolean_optional(3, "exact match")?;
            let case = a.len() < 4 || a.boolean_optional(4, "case sensitive")?;
            if exact && case {
                return ret(lua, lua.create_sequence_from(store.named(&name).into_iter().rev())?);
            }
            if !case {
                name = name.to_lowercase();
            }
            let mut ids: Vec<_> = store
                .ids()
                .filter(|&id| {
                    let value = &store.get(id).unwrap().name;
                    let lower;
                    let value = if case {
                        value
                    } else {
                        lower = value.to_lowercase();
                        &lower
                    };
                    if exact {
                        *value == name
                    } else {
                        value.contains(&name)
                    }
                })
                .collect();
            ids.sort_unstable();
            return ret(lua, lua.create_sequence_from(ids)?);
        }
    };
    let Some(item) = store.get(id) else {
        return warn(
            lua,
            format!("{} item ID {id} does not exist", a.string(2, "item type")?),
        );
    };
    if a.func() == "isAncestorsActive" {
        return ret(lua, store.ancestors_enabled(id));
    }
    let result = lua.create_table()?;
    let mut parent = item.parent;
    while let Some(p) = parent.and_then(|n| store.get(n)) {
        let entry = lua.create_table()?;
        entry.raw_set("name", p.name.as_str())?;
        entry.raw_set("id", p.id)?;
        entry.raw_set("isActive", p.enabled)?;
        entry.raw_set("node", if is_group(p) { "group" } else { "item" })?;
        result.raw_push(entry)?;
        parent = p.parent;
    }
    ret(lua, result)
}

// Mudlet counts deleted items until the unit's outer pass completes.
// Retain only totals, never the items, scripts, or their captured values.
#[derive(Default, Clone, Copy)]
pub(super) struct Pending {
    pub(super) total: usize,
    temp: usize,
    pub(super) patterns: usize,
}

impl Pending {
    pub(super) fn record<T>(&mut self, removed: &[Item<T>]) {
        self.total += removed.len();
        self.temp += removed.iter().filter(|item| item.temporary).count();
    }
}

/// Report the trees themselves, including groups. The active count uses
/// the local enabled flag, matching isActive without the ancestor check.
pub(super) fn stats(lua: &Lua, s: &mut Automation, _: &Args) -> Ret {
    fn counts<T>(lua: &Lua, store: &Store<T>, pending: Pending) -> mlua::Result<mlua::Table> {
        let (mut total, mut temp, mut active) = (pending.total, pending.temp, 0);
        for item in store.ids().filter_map(|id| store.get(id)) {
            total += 1;
            temp += usize::from(item.temporary);
            active += i32::from(item.enabled);
        }
        let result = lua.create_table()?;
        result.raw_set("total", total)?;
        result.raw_set("temp", temp)?;
        result.raw_set("active", active)?;
        Ok(result)
    }
    let stats = lua.create_table()?;
    let triggers = counts(lua, &s.triggers, s.pending_triggers)?;
    let (mut total, mut active) = (s.pending_triggers.patterns, 0);
    for item in s.triggers.ids().filter_map(|id| s.triggers.get(id)) {
        let n = item.data.conditions().count();
        total += n;
        if item.enabled {
            active += n;
        }
    }
    let patterns = lua.create_table()?;
    patterns.raw_set("total", total)?;
    patterns.raw_set("active", active)?;
    triggers.raw_set("patterns", patterns)?;
    // Trigger evaluation runs synchronously in this client. The ingest
    // pipeline decodes text only and does not contribute to matchPool.
    let pool = lua.create_table()?;
    for field in [
        "threads",
        "pooledLines",
        "pooledMicroseconds",
        "sampledLines",
        "savedMilliseconds",
    ] {
        pool.raw_set(field, 0)?;
    }
    pool.raw_set("verdict", "not enough data")?;
    triggers.raw_set("matchPool", pool)?;
    stats.raw_set("triggers", triggers)?;
    stats.raw_set("aliases", counts(lua, &s.aliases, s.pending_aliases)?)?;
    stats.raw_set("timers", counts(lua, &s.timers.store, Pending::default())?)?;
    stats.raw_set("keys", counts(lua, &s.keys, s.pending_keys)?)?;
    stats.raw_set("scripts", counts(lua, &s.named_scripts, Pending::default())?)?;
    let gifs = lua.create_table()?;
    let (mut loaded, mut playing) = (0, 0);
    if let Some(windows) = s.wire.windows.upgrade() {
        for label in windows.borrow().labels.values() {
            loaded += i32::from(label.movie_registered);
            if let Some(movie) = &label.movie {
                playing += i32::from(movie.is_playing());
            }
        }
    }
    gifs.raw_set("total", loaded)?;
    gifs.raw_set("active", playing)?;
    stats.raw_set("gifs", gifs)?;
    ret(lua, stats)
}
