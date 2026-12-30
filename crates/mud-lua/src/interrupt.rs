//! Lets another thread end Lua that is still running.
//!
//! PUC Lua calls a count hook every [`STEP`] instructions. It costs one flag
//! check. Once the player has pressed Emergency stop the hook raises an error on
//! every instruction, so neither `pcall` nor a coroutine can carry on. "Stop
//! this script" does the same until the one call it named has ended.
//!
//! Lua cannot be reached inside one long native call (a slow pattern, a read
//! from a pipe) or inside an `xpcall` message handler: PUC Lua turns hooks off
//! while the handler of a hook's own error runs. [`Interrupt::unstoppable`]
//! finds such a call, and only ending the process ends it.

use crate::automation::{stuck, Automation, SharedAutomation};
use mlua::{HookTriggers, Lua, VmState};
use std::{
    cell::{Cell, RefCell},
    rc::{Rc, Weak},
    sync::{
        atomic::{AtomicBool, AtomicU64, Ordering},
        Arc, Mutex, MutexGuard, PoisonError,
    },
    time::{Duration, Instant},
};

/// Low enough that a loop around slow API calls still ends promptly.
const STEP: u32 = 1000;

/// How long a script has to end after a stop before it counts as unstoppable.
pub const GRACE: Duration = Duration::from_secs(2);

pub const STOPPED: &str = "Stopped by Emergency stop";
pub const STOPPED_ONE: &str = "Stopped by Stop this script";

/// What keeps the session busy, as short plain text for the page.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Running {
    /// Never used twice. 0 for code that belongs to no call M*st can stop.
    pub call: u64,
    /// Empty with `call` 0.
    pub kind: &'static str,
    pub name: String,
    pub package: String,
    /// `chunk:line`, unless the name says enough.
    pub place: String,
}

/// The player's stop request. The console server raises it from its own thread
/// and the session takes it. Profile reloads keep the same one.
#[derive(Clone)]
pub struct Interrupt(Arc<Flags>);

struct Flags {
    raised: AtomicBool,
    /// Milliseconds after `epoch` when the hook first fired in this turn of the
    /// session's loop. 0 while no script is keeping it busy.
    busy: AtomicU64,
    /// Goes up by one when the session enters a script and when it is back, so
    /// it is odd inside one and no call ever has the number of another.
    entered: AtomicU64,
    /// Milliseconds after `epoch` when `entered` last became odd.
    began: AtomicU64,
    /// The first stop that a call got: its number in `entered` and the time.
    asked: Mutex<(u64, u64)>,
    /// Only [`Interrupt::stop`] is called from another thread. It must see
    /// whether the call still runs, so it changes `stop` under this lock.
    running: Mutex<Option<Running>>,
    /// `running` for the session's own thread: its call plus 1, or 0.
    published: AtomicU64,
    /// The call to end. It is on the stack for as long as this is not 0.
    stop: AtomicU64,
    calls: AtomicU64,
    epoch: Instant,
}

impl Default for Interrupt {
    fn default() -> Self {
        Self(Arc::new(Flags {
            raised: AtomicBool::new(false),
            busy: AtomicU64::new(0),
            entered: AtomicU64::new(0),
            began: AtomicU64::new(0),
            asked: Mutex::default(),
            running: Mutex::default(),
            published: AtomicU64::new(0),
            stop: AtomicU64::new(0),
            calls: AtomicU64::new(0),
            epoch: Instant::now(),
        }))
    }
}

impl Interrupt {
    pub fn raise(&self) {
        self.ask();
        self.0.raised.store(true, Ordering::Release);
    }

    /// Notes when the call the session is in was first asked to end. Asking
    /// again does not start [`GRACE`] over.
    fn ask(&self) {
        if let Some(call) = self.inside() {
            let mut asked = self.0.asked.lock().unwrap_or_else(PoisonError::into_inner);
            if asked.0 != call || self.stopping().is_none() {
                *asked = (call, self.millis());
            }
        }
    }

    /// The session goes from its own code into a script.
    pub(crate) fn enter(&self) {
        self.0.began.store(self.millis(), Ordering::Relaxed);
        self.0.entered.fetch_add(1, Ordering::Release);
    }

    pub(crate) fn leave(&self) {
        self.0.entered.fetch_add(1, Ordering::Release);
    }

    /// The number of the call the session is in, if it is in a script.
    pub fn inside(&self) -> Option<u64> {
        Some(self.0.entered.load(Ordering::Acquire)).filter(|call| call % 2 == 1)
    }

    /// The call the session is still in although [`GRACE`] has passed since
    /// [`Self::raise`] or [`Self::stop`] asked it to end.
    pub fn unstoppable(&self) -> Option<u64> {
        let (call, since) = *self.0.asked.lock().unwrap_or_else(PoisonError::into_inner);
        let late = self.millis().saturating_sub(since) >= GRACE.as_millis() as u64;
        self.inside()
            .filter(|inside| *inside == call && late && self.stopping().is_some())
    }

    pub fn raised(&self) -> bool {
        self.0.raised.load(Ordering::Acquire)
    }

    /// The session's loop is running again. True if a stop was asked for.
    pub fn take(&self) -> bool {
        self.rest();
        self.0.raised.swap(false, Ordering::AcqRel)
    }

    /// The session has nothing to do and waits. Scripts do not keep it busy.
    pub fn rest(&self) {
        self.0.busy.store(0, Ordering::Relaxed);
        self.publish(None);
    }

    pub(crate) fn millis(&self) -> u64 {
        self.0.epoch.elapsed().as_millis() as u64 + 1
    }

    /// How long Lua has kept the session from its loop.
    pub fn busy_for(&self) -> Duration {
        // One native call can last without the hook ever firing.
        let inside = self.inside().map(|_| self.0.began.load(Ordering::Relaxed));
        let hooked = Some(self.0.busy.load(Ordering::Relaxed)).filter(|since| *since != 0);
        inside.into_iter().chain(hooked).min().map_or(Duration::ZERO, |since| {
            Duration::from_millis(self.millis().saturating_sub(since))
        })
    }

    fn lock(&self) -> MutexGuard<'_, Option<Running>> {
        self.0.running.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// For the page, from any thread.
    pub fn running(&self) -> Option<Running> {
        self.lock().clone()
    }

    /// Ends one call from any thread. False if it is no longer the one named,
    /// so a late click cannot reach what runs now.
    pub fn stop(&self, call: u64) -> bool {
        let running = self.lock();
        let found = call != 0 && running.as_ref().is_some_and(|running| running.call == call);
        if found {
            self.ask();
            self.0.stop.store(call, Ordering::Release);
        }
        found
    }

    pub(crate) fn next_call(&self) -> u64 {
        self.0.calls.fetch_add(1, Ordering::Relaxed) + 1
    }

    pub(crate) fn published(&self, call: u64) -> bool {
        self.0.published.load(Ordering::Relaxed) == call + 1
    }

    pub(crate) fn publish(&self, running: Option<Running>) {
        let published = running.as_ref().map_or(0, |running| running.call + 1);
        if published != self.0.published.load(Ordering::Relaxed) {
            *self.lock() = running;
            self.0.published.store(published, Ordering::Relaxed);
        }
    }

    /// The call has ended. True if the player stopped it.
    pub(crate) fn left(&self, call: u64) -> bool {
        let mut running = self.lock();
        if running.as_ref().is_some_and(|running| running.call == call) {
            *running = None;
            self.0.published.store(0, Ordering::Relaxed);
        }
        let stopped = self
            .0
            .stop
            .compare_exchange(call, 0, Ordering::AcqRel, Ordering::Relaxed);
        stopped.is_ok()
    }

    pub(crate) fn stopping(&self) -> Option<&'static str> {
        if self.raised() {
            return Some(STOPPED);
        }
        (self.0.stop.load(Ordering::Acquire) != 0).then_some(STOPPED_ONE)
    }

    fn mark_busy(&self) {
        if self.0.busy.load(Ordering::Relaxed) == 0 {
            self.0.busy.store(self.millis(), Ordering::Relaxed);
        }
    }

    /// A native wait calls this between short parts. The error says why the
    /// script must end. Pass the state if the caller has borrowed it.
    pub(crate) fn pause(&self, lua: &Lua, state: Option<&Automation>) -> Result<(), &'static str> {
        if let Some(why) = self.stopping() {
            return Err(why);
        }
        self.mark_busy();
        let watch = lua.app_data_ref::<Watch>().map(|watch| watch.clone());
        if let Some(watch) = watch {
            watch.note(lua, state);
        }
        Ok(())
    }

    /// Sleep for a script.
    pub(crate) fn sleep(&self, lua: &Lua, state: Option<&Automation>, mut rest: Duration) -> Result<(), &'static str> {
        loop {
            self.pause(lua, state)?;
            if rest.is_zero() {
                return Ok(());
            }
            let part = rest.min(Duration::from_millis(50));
            std::thread::sleep(part);
            rest -= part;
        }
    }

    /// Watch every coroutine of `lua` too. Call before scripts load.
    pub fn watch(&self, lua: &Lua, automation: &SharedAutomation) -> mlua::Result<()> {
        let watch = Watch {
            interrupt: self.clone(),
            automation: Rc::downgrade(automation),
            limit: Rc::default(),
            tightened: Rc::default(),
        };
        lua.set_app_data(watch.clone());
        stuck::watch(lua, self);
        watch.hook(lua, STEP)
    }

    /// The one watching this Lua.
    pub fn of(lua: &Lua) -> Option<Self> {
        lua.app_data_ref::<Watch>().map(|watch| watch.interrupt.clone())
    }
}

#[derive(Clone)]
struct Watch {
    interrupt: Interrupt,
    automation: Weak<RefCell<Automation>>,
    limit: Rc<Cell<Option<(Instant, &'static str)>>>,
    /// Some coroutine may still have the one-instruction hook.
    tightened: Rc<Cell<bool>>,
}

impl Watch {
    fn note(&self, lua: &Lua, borrowed: Option<&Automation>) {
        stuck::note(lua, &self.interrupt, &|describe| match borrowed {
            Some(state) => describe(state),
            // A failed borrow is tried again at the next step.
            None => {
                if let Some(shared) = self.automation.upgrade() {
                    if let Ok(state) = shared.try_borrow() {
                        describe(&state);
                    }
                }
            }
        });
    }

    /// Sets the running coroutine and every one created from now on.
    fn hook(&self, lua: &Lua, step: u32) -> mlua::Result<()> {
        let watch = self.clone();
        lua.set_global_hook(HookTriggers::new().every_nth_instruction(step), move |lua, debug| {
            let why = watch.interrupt.stopping().or_else(|| {
                let (end, message) = watch.limit.get()?;
                (Instant::now() > end).then_some(message)
            });
            let Some(why) = why else {
                watch.interrupt.mark_busy();
                watch.note(lua, None);
                if watch.tightened.get() {
                    watch.hook(lua, STEP)?;
                }
                return Ok(VmState::Continue);
            };
            watch.tightened.set(true);
            watch.hook(lua, 1)?;
            let place = debug.source().short_src.map(|s| s.into_owned()).unwrap_or_default();
            Err(mlua::Error::runtime(match debug.current_line() {
                Some(line) => format!("{place}:{line}: {why}"),
                None => why.to_owned(),
            }))
        })
    }
}

/// Runs `body` and ends its Lua with `message` after `limit`.
pub fn limited<T>(lua: &Lua, limit: Duration, message: &'static str, body: impl FnOnce() -> T) -> T {
    let slot = lua.app_data_ref::<Watch>().map(|watch| watch.limit.clone());
    let Some(slot) = slot else { return body() };
    let outer = slot.replace(Some((Instant::now() + limit, message)));
    let result = body();
    slot.set(outer);
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Time goes by: everything noted so far is that much older.
    fn later(interrupt: &mut Interrupt, by: Duration) {
        Arc::get_mut(&mut interrupt.0).unwrap().epoch -= by;
    }

    #[test]
    fn only_the_call_that_ignored_a_stop_for_a_while_is_unstoppable() {
        let mut interrupt = Interrupt::default();
        interrupt.raise();
        later(&mut interrupt, GRACE);
        assert_eq!(interrupt.unstoppable(), None, "no script runs");
        interrupt.take();

        interrupt.enter();
        let call = interrupt.inside().unwrap();
        later(&mut interrupt, GRACE * 5);
        assert_eq!(interrupt.unstoppable(), None, "nobody asked it to stop");
        interrupt.raise();
        assert_eq!(interrupt.unstoppable(), None, "it had no time to stop");
        later(&mut interrupt, GRACE - Duration::from_millis(500));
        interrupt.raise();
        assert_eq!(interrupt.unstoppable(), None, "a double click is no second chance");
        later(&mut interrupt, Duration::from_millis(500));
        assert_eq!(interrupt.unstoppable(), Some(call), "asking again does not start over");

        interrupt.leave();
        assert_eq!(interrupt.unstoppable(), None, "it ended after all");
        interrupt.enter();
        assert_ne!(interrupt.inside(), Some(call));
        assert_eq!(interrupt.unstoppable(), None, "the next call was not asked");
    }

    #[test]
    fn a_stop_that_was_obeyed_does_not_count_against_the_rest_of_the_call() {
        let mut interrupt = Interrupt::default();
        interrupt.enter();
        let running = Running {
            call: 7,
            ..Running::default()
        };
        interrupt.publish(Some(running.clone()));
        assert!(!interrupt.stop(8));
        assert!(interrupt.stop(7));
        later(&mut interrupt, GRACE);
        assert_eq!(interrupt.unstoppable(), interrupt.inside());
        assert!(interrupt.left(7));
        assert_eq!(interrupt.unstoppable(), None, "the caller of the stopped item goes on");
        interrupt.raise();
        assert_eq!(interrupt.unstoppable(), None, "and gets its own time to stop");
    }

    #[test]
    fn a_native_call_is_busy_before_the_hook_ever_fires() {
        let mut interrupt = Interrupt::default();
        later(&mut interrupt, GRACE);
        assert_eq!(interrupt.busy_for(), Duration::ZERO);
        interrupt.enter();
        later(&mut interrupt, GRACE);
        assert!(interrupt.busy_for() >= GRACE);
        interrupt.leave();
        assert_eq!(interrupt.busy_for(), Duration::ZERO);
    }

    #[test]
    fn a_session_that_waits_is_not_busy_and_keeps_a_stop() {
        let interrupt = Interrupt::default();
        interrupt.0.busy.store(1, Ordering::Relaxed);
        interrupt.publish(Some(Running::default()));
        interrupt.raise();
        interrupt.rest();
        assert_eq!(interrupt.busy_for(), Duration::ZERO);
        assert!(interrupt.running().is_none());
        assert!(interrupt.take(), "the stop was not handled yet");
    }
}
