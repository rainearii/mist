//! Which item is running, so that the player can stop that one alone.
//!
//! Every call into a script pushes a [`Frame`]. Lua's count hook looks at the
//! frames while the session is stuck and publishes the innermost call that has
//! run for [`NAMED`] in [`Interrupt`], where the console's thread reads it.
//! Stopping that call also switches its item off until M*st restarts.

use super::*;
use crate::interrupt::{Interrupt, Running};

/// A call this old is what keeps the scripts busy. Many short calls in a row
/// have no single culprit, so none of them is named.
const NAMED: u64 = 1000;
/// Names come from packages. The page shows them on one line.
const LONGEST: usize = 80;

pub(crate) enum Who {
    Item(Kind, ItemId),
    /// A handler of this event that belongs to no script item. Other.lua runs
    /// all of them from one function, so only the event tells them apart.
    Handler(String),
    /// Part of the call around it.
    Inside,
}

struct Frame {
    /// Only expandAlias called by an alias script parks its command. A
    /// trigger or other script it invokes runs under its own caller.
    alias: bool,
    who: Who,
    /// When the hook first saw it. 0 before.
    seen: u64,
    /// Set once it was published.
    call: u64,
}

#[derive(Default)]
struct Frames {
    /// Outermost first.
    stack: RefCell<Vec<Frame>>,
    /// When the hook first saw code outside any item since the last call. 0
    /// before.
    loose: Cell<u64>,
    /// Looking it up in Lua for every call would cost more.
    interrupt: RefCell<Option<Interrupt>>,
}

/// The scripts running in this Lua.
fn frames(lua: &Lua) -> Rc<Frames> {
    if let Some(frames) = lua.app_data_ref::<Rc<Frames>>() {
        return frames.clone();
    }
    let frames = Rc::<Frames>::default();
    lua.set_app_data(frames.clone());
    frames
}

pub(crate) fn watch(lua: &Lua, interrupt: &Interrupt) {
    frames(lua).interrupt.replace(Some(interrupt.clone()));
}

pub(super) fn alias_is_calling(lua: &Lua) -> bool {
    frames(lua).stack.borrow().last().is_some_and(|frame| frame.alias)
}

/// Also returns the call's id if the player stopped it.
fn enter<T>(lua: &Lua, alias: bool, who: Who, run: impl FnOnce() -> T) -> (T, Option<u64>) {
    let frames = frames(lua);
    frames.loose.set(0);
    let depth = frames.stack.borrow().len();
    frames.stack.borrow_mut().push(Frame {
        alias,
        who,
        seen: 0,
        call: 0,
    });
    let outermost = |told: fn(&Interrupt)| {
        if let (0, Some(interrupt)) = (depth, &*frames.interrupt.borrow()) {
            told(interrupt);
        }
    };
    outermost(Interrupt::enter);
    let result = run();
    outermost(Interrupt::leave);
    let call = frames.stack.borrow().get(depth).map_or(0, |frame| frame.call);
    frames.stack.borrow_mut().truncate(depth);
    let stopped = call != 0 && Interrupt::of(lua).is_some_and(|interrupt| interrupt.left(call));
    (result, stopped.then_some(call))
}

/// For Lua that belongs to the script around it, or to no item at all.
pub fn with_caller<T>(lua: &Lua, alias: bool, run: impl FnOnce() -> T) -> T {
    enter(lua, alias, Who::Inside, run).0
}

/// A stopped handler belongs to no item, so it stays registered.
pub(super) fn call_handler<T>(lua: &Lua, event: &str, run: impl FnOnce() -> T) -> T {
    enter(lua, false, Who::Handler(event.into()), run).0
}

/// The item is off before anything else in this turn can run it again.
pub(super) fn call_item<T>(lua: &Lua, shared: &SharedAutomation, kind: Kind, id: ItemId, run: impl FnOnce() -> T) -> T {
    let (result, stopped) = enter(lua, matches!(kind, Kind::Alias), Who::Item(kind, id), run);
    if let Some(call) = stopped {
        shared.borrow_mut().hold(call, kind, id);
    }
    result
}

/// Calls back with the state, unless a script's caller has it borrowed.
pub(crate) type WithState<'a> = dyn Fn(&mut dyn FnMut(&Automation)) + 'a;

/// Called while Lua keeps the session busy. Publishes a change of culprit.
pub(crate) fn note(lua: &Lua, interrupt: &Interrupt, state: &WithState) {
    let now = interrupt.millis();
    let running = frames(lua);
    let mut frames = running.stack.borrow_mut();
    for frame in frames.iter_mut().rev().take_while(|frame| frame.seen == 0) {
        frame.seen = now;
    }
    let old = |since: u64| now.saturating_sub(since) >= NAMED;
    let named = |frame: &&mut Frame| !matches!(frame.who, Who::Inside);
    let loose = !frames.iter_mut().any(|frame| named(&frame));
    let culprit = match frames.first() {
        Some(first) if !old(first.seen) => None,
        _ => frames.iter_mut().rev().filter(named).find(|frame| old(frame.seen)),
    };
    let Some(frame) = culprit else {
        if loose && running.loose.get() == 0 {
            running.loose.set(now);
        }
        // It may have been seen in an earlier turn of the session's loop.
        if !loose || !old(running.loose.get()) || interrupt.busy_for().as_millis() < NAMED.into() {
            interrupt.publish(None);
        } else if !interrupt.published(0) {
            let (place, source) = place(lua);
            state(&mut |state| {
                interrupt.publish(Some(Running {
                    place: capped(&place),
                    package: state
                        .package_sources
                        .get(&source)
                        .map(|name| capped(name))
                        .unwrap_or_default(),
                    ..Default::default()
                }));
            });
        }
        return;
    };
    if frame.call == 0 {
        frame.call = interrupt.next_call();
    }
    if interrupt.published(frame.call) {
        return;
    }
    let (place, source) = place(lua);
    state(&mut |state| {
        let mut running = match &frame.who {
            Who::Item(kind, id) => state.describe(*kind, *id),
            Who::Handler(event) => Running {
                kind: "event handler",
                name: capped(event),
                package: state
                    .package_sources
                    .get(&source)
                    .map(|name| capped(name))
                    .unwrap_or_default(),
                place: capped(&place),
                ..Default::default()
            },
            Who::Inside => return,
        };
        running.call = frame.call;
        // A number tells the player little about a temporary item.
        if matches!(&frame.who, Who::Item(_, id) if running.name == id.to_string()) {
            running.place = capped(&place);
        }
        interrupt.publish(Some(running));
    });
}

/// `chunk:line` and the full chunk name of the innermost Lua function.
fn place(lua: &Lua) -> (String, String) {
    for level in 0..16 {
        let found = lua.inspect_stack(level, |frame| {
            let line = frame.current_line()?;
            let source = frame.source();
            let chunk = source.short_src.unwrap_or_default();
            Some((
                format!("{chunk}:{line}"),
                source.source.unwrap_or_default().into_owned(),
            ))
        });
        match found {
            None => break,
            Some(Some(found)) => return found,
            Some(None) => {}
        }
    }
    Default::default()
}

/// Player or package text for one line of the page. Control characters and
/// marks that reorder text could disguise the rest of the line.
fn capped(text: &str) -> String {
    let plain = |c: &char| {
        !c.is_control() && !matches!(c, '\u{200e}' | '\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
    };
    let mut chars = text.chars().filter(plain);
    let mut short: String = chars.by_ref().take(LONGEST).collect();
    if chars.next().is_some() {
        short.push('…');
    }
    short
}

/// An item the player stopped. It is off, but still saved as on.
pub(super) struct Held {
    call: u64,
    kind: Kind,
    id: ItemId,
    label: Running,
}

fn top<T>(store: &Store<T>, mut id: ItemId) -> ItemId {
    while let Some(parent) = store.get(id).and_then(|item| item.parent) {
        id = parent;
    }
    id
}

/// Runs `$body` with `$item` bound to the item in whichever store has it.
macro_rules! with_item {
    ($state:expr, $kind:expr, $get:ident($id:expr), $item:ident => $body:expr) => {
        match $kind {
            Kind::Trigger => $state.triggers.$get($id).map(|$item| $body),
            Kind::Alias => $state.aliases.$get($id).map(|$item| $body),
            Kind::Timer => $state.timers.store.$get($id).map(|$item| $body),
            Kind::Key => $state.keys.$get($id).map(|$item| $body),
            Kind::Script => $state.named_scripts.$get($id).map(|$item| $body),
            Kind::Button => $state.buttons.$get($id).map(|$item| $body),
        }
    };
}

impl Automation {
    fn describe(&self, kind: Kind, id: ItemId) -> Running {
        let (what, name, root) = match kind {
            Kind::Trigger => (
                "trigger",
                self.triggers.get(id).map(|i| &i.name),
                top(&self.triggers, id),
            ),
            Kind::Alias => ("alias", self.aliases.get(id).map(|i| &i.name), top(&self.aliases, id)),
            Kind::Timer => (
                "timer",
                self.timers.store.get(id).map(|i| &i.name),
                top(&self.timers.store, id),
            ),
            Kind::Key => ("key", self.keys.get(id).map(|i| &i.name), top(&self.keys, id)),
            Kind::Script => ("script", self.named_scripts.get(id).map(|i| &i.name), id),
            Kind::Button => ("button", self.buttons.get(id).map(|i| &i.name), id),
        };
        // The order of `action_roots`.
        let slot = match kind {
            Kind::Key => Some(0),
            Kind::Alias => Some(1),
            Kind::Trigger => Some(2),
            Kind::Timer => Some(3),
            Kind::Script | Kind::Button => None,
        };
        let package = match kind {
            Kind::Script => self
                .named_scripts
                .get(id)
                .and_then(|item| Some(&item.data.as_ref()?.package)),
            Kind::Button => self.buttons.get(id).map(|item| &item.data.package),
            _ => self.temporary_owners[kind as usize].get(&root).or_else(|| {
                self.package_roots
                    .iter()
                    .find(|(_, roots)| slot.is_some_and(|slot| roots[slot].contains(&root)))
                    .map(|(package, _)| package)
            }),
        };
        Running {
            kind: what,
            name: name.map_or_else(|| id.to_string(), |name| capped(name)),
            package: package.map(|name| capped(name)).unwrap_or_default(),
            ..Default::default()
        }
    }

    /// Switches one item off without saving that. An item that is already off
    /// or gone, such as a one-shot timer, needs nothing.
    fn hold(&mut self, call: u64, kind: Kind, id: ItemId) {
        if with_item!(self, kind, get(id), item => item.enabled) != Some(true) {
            return;
        }
        let label = self.describe(kind, id);
        if matches!(kind, Kind::Timer) {
            // Timers inside it that were about to follow this firing.
            self.timers.stop(id);
        }
        with_item!(self, kind, get_mut(id), item => {
            item.enabled = false;
            item.held = true;
        });
        self.forget_disabled_matches();
        let mut held = std::mem::take(&mut self.held_items);
        held.retain(|entry| self.is_held(entry));
        held.push(Held { call, kind, id, label });
        self.held_items = held;
    }

    /// Items [`Self::hold`] switched off that nothing has switched on since.
    pub fn held_items(&self) -> Vec<Running> {
        let held = self.held_items.iter().filter(|entry| self.is_held(entry));
        held.map(|entry| Running {
            call: entry.call,
            ..entry.label.clone()
        })
        .collect()
    }

    fn is_held(&self, entry: &Held) -> bool {
        with_item!(self, entry.kind, get(entry.id), item => item.held) == Some(true)
    }
}

/// Turns on the item that the player stopped as `call`. False if it is gone or
/// on already.
pub fn release(lua: &Lua, shared: &SharedAutomation, call: u64) -> bool {
    let mut state = shared.borrow_mut();
    let found = state.held_items.iter().find(|entry| entry.call == call);
    let Some((kind, id)) = found.map(|entry| (entry.kind, entry.id)) else {
        return false;
    };
    let was = with_item!(state, kind, get_mut(id), item => {
        item.enabled |= item.held;
        std::mem::take(&mut item.held)
    });
    if was != Some(true) {
        return false;
    }
    if matches!(kind, Kind::Timer) {
        let now = state.now();
        state.timers.enable_scripted(id, now);
    }
    drop(state);
    if matches!(kind, Kind::Script) {
        run_saved_scripts(lua, shared);
    }
    true
}

#[cfg(test)]
mod tests {
    use super::capped;

    #[test]
    fn names_are_short_plain_text() {
        assert_eq!(capped("spin"), "spin");
        assert_eq!(capped("a\n\u{202e}b\u{1b}[c"), "ab[c");
        assert_eq!(capped(&"é".repeat(80)), "é".repeat(80));
        assert_eq!(capped(&"é".repeat(81)), "é".repeat(80) + "…");
    }
}
