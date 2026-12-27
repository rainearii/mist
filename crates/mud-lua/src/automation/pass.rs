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

pub(super) fn run(
    lua: &Lua,
    shared: &SharedAutomation,
    line: LineInput<'_>,
    target: Option<&PaintTarget>,
) -> mlua::Result<()> {
    let (outer, mut next, roots) = {
        let mut state = shared.borrow_mut();
        let pass = &mut state.pass;
        pass.depth += 1;
        let outer = pass.current.take();
        let next = pass.added.len();
        let mut roots = state.triggers.roots();
        if state.pass.overflow {
            let last = state.pass.added[MAX_ADDITIONS - 1].id;
            roots = &roots[..roots.partition_point(|&id| id <= last)];
        }
        (outer, next, roots.to_vec())
    };
    let result = (|| {
        for id in roots {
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
            run_trigger(lua, shared, id, line, 0, target)?;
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
            run_trigger(lua, shared, root.id, line, 0, target)?;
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
