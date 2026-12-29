//! Mudlet TriggerUnit offers new roots the current line after its snapshot.
//! Descendants run through their root and inherit its creation generation.
use super::*;

const MAX_GENERATIONS: usize = 1000;
const MAX_ADDITIONS: usize = 20_000;

#[derive(Clone, Copy)]
struct Added {
    id: ItemId,
    chain: ItemId,
    generation: usize,
}

#[derive(Default)]
pub(super) struct Pass {
    depth: usize,
    current: Option<Added>,
    added: Vec<Added>,
    overflow: bool,
    last_warning: Option<Duration>,
    pub(super) warning: Option<String>,
    /// Room for the line with its LF, used again by the next line.
    pub(super) subject: String,
    /// Visit every trigger, for tests that compare the two ways.
    #[cfg(test)]
    visit_all: bool,
}

impl Automation {
    /// An input feed from this callback must restore the caller's Lua globals.
    pub fn processing_triggers_or_aliases(&self) -> bool {
        self.pass.depth != 0 || self.alias_depth != 0
    }

    // Each unit defers cleanup independently during nested dispatch.
    pub(super) fn release_pending_counts(&mut self) {
        self.pending_keys = Default::default();
        if self.alias_depth == 0 {
            self.pending_aliases = Default::default();
        }
        if self.pass.depth == 0 {
            self.pending_triggers = Default::default();
        }
    }

    pub(super) fn add_trigger(
        &mut self,
        name: Option<&str>,
        parent: Option<ItemId>,
        temporary: bool,
        trigger: Trigger,
    ) -> Option<ItemId> {
        let id = self.triggers.add(name, parent, temporary, trigger)?;
        if parent.is_some() || self.pass.depth == 0 {
            return Some(id);
        }
        if self.pass.added.len() == MAX_ADDITIONS {
            if !self.pass.overflow {
                self.errors.push(format!(
                    "More than {MAX_ADDITIONS} triggers created while processing one line. Remaining triggers deferred."
                ));
                self.pass.overflow = true;
            }
            return Some(id);
        }
        // A batch armed by an existing trigger starts independent chains.
        let current = self.pass.current;
        self.pass.added.push(Added {
            id,
            chain: current.map_or(id, |root| root.chain),
            generation: current.map_or(1, |root| root.generation + 1),
        });
        Some(id)
    }

    fn stop_chain(&mut self, lua: &Lua, root: Added) {
        let Some(trigger) = self.triggers.get(root.id).filter(|t| t.enabled) else {
            return;
        };
        let message = format!("Trigger processing stopped to prevent a freeze: trigger '{}' exceeded {MAX_GENERATIONS} generations on one line.", trigger.name);
        self.errors.push(message.clone());
        let now = self.now();
        if self
            .pass
            .last_warning
            .is_none_or(|last| now.saturating_sub(last) >= Duration::from_secs(10))
        {
            self.pass.last_warning = Some(now);
            self.pass.warning = Some(message);
        }
        // A nested feed can trip the budget of a chain started on the outer
        // line. Retire that chain across the entire queue, leaving siblings.
        for index in 0..self.pass.added.len() {
            let added = self.pass.added[index];
            if added.chain != root.chain {
                continue;
            }
            let Some(item) = self.triggers.get_mut(added.id) else {
                continue;
            };
            if item.temporary {
                let removed = self.triggers.remove(added.id);
                self.free(lua, Kind::Trigger, &removed);
            } else {
                item.enabled = false;
            }
        }
    }
}

/// The triggers one line can match. The rest would do nothing at their turn.
pub(super) struct Picks {
    /// By parent, then id.
    ids: Vec<(Option<ItemId>, ItemId)>,
    /// Later triggers are not in the index yet, so each gets its turn.
    newest: ItemId,
    opened: u64,
}

impl Picks {
    fn new(state: &mut Automation, text: &str) -> Self {
        state.index.sync(&state.triggers);
        let mut found = state.index.candidates(text);
        // These act on lines that they do not match, too.
        found.extend(state.sequences.keys());
        found.extend(state.remaining_open.keys());
        let mut ids: Vec<_> = found
            .into_iter()
            .filter_map(|id| Some((state.triggers.get(id)?.parent, id)))
            .collect();
        ids.sort_unstable();
        Self {
            ids,
            newest: state.index.newest(),
            opened: state.opened,
        }
    }

    fn below(&self, parent: Option<ItemId>) -> impl Iterator<Item = ItemId> + '_ {
        let from = self.ids.partition_point(|(p, _)| *p < parent);
        self.ids[from..]
            .iter()
            .take_while(move |(p, _)| *p == parent)
            .map(|(_, id)| *id)
    }
}

/// The triggers under one parent as they were at the start, in order: all of
/// them, or the picked ones.
pub(super) struct Walk {
    parent: Option<ItemId>,
    ids: std::vec::IntoIter<ItemId>,
    /// The one whose turn came last.
    after: ItemId,
    last: ItemId,
    opened: u64,
}

impl Walk {
    pub(super) fn new(state: &Automation, parent: Option<ItemId>, picks: Option<&Picks>) -> Self {
        let siblings = siblings(state, parent);
        let last = siblings.last().copied().unwrap_or(0);
        let ids = picks.map_or_else(|| siblings.to_vec(), |picks| picked(state, picks, parent, 0, last));
        Self {
            parent,
            ids: ids.into_iter(),
            after: 0,
            last,
            opened: state.opened,
        }
    }

    fn stop_after(&mut self, last: ItemId) {
        let mut ids: Vec<ItemId> = std::mem::take(&mut self.ids).collect();
        ids.truncate(ids.partition_point(|id| *id <= last));
        self.ids = ids.into_iter();
    }

    pub(super) fn next(&mut self, shared: &SharedAutomation, picks: Option<&Picks>) -> Option<ItemId> {
        if let Some(picks) = picks {
            let state = shared.borrow();
            if state.opened != self.opened {
                // A script held a trigger open whose turn may still come.
                self.opened = state.opened;
                self.ids = picked(&state, picks, self.parent, self.after, self.last).into_iter();
            }
        }
        self.after = self.ids.next()?;
        Some(self.after)
    }
}

fn siblings(state: &Automation, parent: Option<ItemId>) -> &[ItemId] {
    match parent {
        Some(parent) => state.triggers.get(parent).map_or(&[], |item| &item.children),
        None => state.triggers.roots(),
    }
}

fn picked(state: &Automation, picks: &Picks, parent: Option<ItemId>, after: ItemId, last: ItemId) -> Vec<ItemId> {
    let mut ids: Vec<_> = picks.below(parent).collect();
    ids.extend(state.index.always(parent));
    let new = siblings(state, parent);
    ids.extend(&new[new.partition_point(|id| *id <= picks.newest)..]);
    if state.opened != picks.opened {
        let below = |id: &&ItemId| state.triggers.get(**id).is_some_and(|item| item.parent == parent);
        ids.extend(state.remaining_open.keys().filter(below));
    }
    ids.retain(|id| (after + 1..=last).contains(id));
    ids.sort_unstable();
    ids.dedup();
    ids
}

pub(super) fn run(
    lua: &Lua,
    shared: &SharedAutomation,
    line: LineInput<'_>,
    target: Option<&PaintTarget>,
) -> mlua::Result<()> {
    let (outer, mut next, mut walk, picks) = {
        let mut state = shared.borrow_mut();
        let pass = &mut state.pass;
        pass.depth += 1;
        let outer = pass.current.take();
        let next = pass.added.len();
        // The turn of a trigger that this line added also counts its
        // generation, so a nested pass that can meet one visits them all.
        let indexed = next == 0 && line.regex_text.is_none();
        #[cfg(test)]
        let indexed = indexed && !state.pass.visit_all;
        let picks = indexed.then(|| Picks::new(&mut state, line.text));
        let mut walk = Walk::new(&state, None, picks.as_ref());
        if state.pass.overflow {
            walk.stop_after(state.pass.added[MAX_ADDITIONS - 1].id);
        }
        (outer, next, walk, picks)
    };
    let picks = picks.as_ref();
    let result = (|| {
        while let Some(id) = walk.next(shared, picks) {
            if next != 0 {
                // The nested pass's snapshot already includes earlier additions.
                let mut state = shared.borrow_mut();
                let added = &state.pass.added[..next];
                let birth = added.binary_search_by_key(&id, |r| r.id).ok().map(|i| added[i]);
                if let Some(root) = birth.filter(|r| r.generation > MAX_GENERATIONS) {
                    state.stop_chain(lua, root);
                    continue;
                }
                state.pass.current = birth;
            }
            run_trigger(lua, shared, id, line, 0, target, picks)?;
        }
        loop {
            let root = {
                let mut state = shared.borrow_mut();
                let Some(&root) = state.pass.added.get(next) else { break };
                next += 1;
                if root.generation > MAX_GENERATIONS {
                    state.stop_chain(lua, root);
                    continue;
                }
                state.pass.current = Some(root);
                root
            };
            run_trigger(lua, shared, root.id, line, 0, target, picks)?;
        }
        Ok(())
    })();
    let mut state = shared.borrow_mut();
    state.pass.depth -= 1;
    state.pass.current = outer;
    state.release_pending_counts();
    if state.pass.depth == 0 {
        state.pass.added.clear();
        state.pass.overflow = false;
    }
    result
}

#[cfg(test)]
#[path = "pass_tests.rs"]
mod tests;
