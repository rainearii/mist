//! Ends this process when a script holds the session in a call that cannot be
//! interrupted. Nothing on the session's thread runs any more, so what a
//! normal exit does for the programs it started is done here.
use crate::bridge::Command;
use mud_lua::interrupt::Interrupt;
use std::{
    sync::{Mutex, PoisonError},
    thread,
    time::{Duration, Instant},
};
use tokio::sync::mpsc::{error::TrySendError, Sender};

static CHILDREN: Mutex<Vec<u32>> = Mutex::new(Vec::new());

/// A program that must not outlive this process. Keep it next to the handle:
/// the handle also keeps the system from giving the number to another program.
pub(crate) struct Child(Option<u32>);

impl Child {
    pub(crate) fn new(child: &tokio::process::Child) -> Self {
        let id = child.id();
        CHILDREN.lock().unwrap_or_else(PoisonError::into_inner).extend(id);
        Self(id)
    }
}

impl Drop for Child {
    fn drop(&mut self) {
        let mut children = CHILDREN.lock().unwrap_or_else(PoisonError::into_inner);
        children.retain(|id| Some(*id) != self.0);
    }
}

/// A running script gets this long after Quit before it is stopped. The
/// launcher waits 5 seconds in all.
const QUIT: Duration = Duration::from_millis(2500);
/// The same for scripts that start later, such as those that save on exit.
const CLOSING: Duration = Duration::from_secs(10);

/// Sees to it that Quit ends Mist, whatever a script does. `full` is the queue
/// if it had no room for the command yet.
pub(crate) fn follow_quit(interrupt: Interrupt, mut full: Option<Sender<Command>>) {
    thread::spawn(move || {
        let first = interrupt.inside();
        let mut current = (first, Instant::now());
        loop {
            full = full.filter(|input| matches!(input.try_send(Command::Quit), Err(TrySendError::Full(_))));
            let inside = interrupt.inside();
            if inside != current.0 {
                current = (inside, Instant::now());
            }
            let patience = if inside == first { QUIT } else { CLOSING };
            if inside.is_some() && current.1.elapsed() >= patience {
                interrupt.raise();
            }
            if interrupt.unstoppable().is_some() {
                now();
            }
            thread::sleep(Duration::from_millis(50));
        }
    });
}

/// Ends the process if the session is still stuck in `call`, once the answer
/// to the page is out.
pub(crate) fn soon(interrupt: Interrupt, call: u64) {
    thread::spawn(move || {
        thread::sleep(Duration::from_millis(200));
        if interrupt.unstoppable() == Some(call) {
            now();
        }
    });
}

/// The session's thread is inside the script, so no new save starts. Those that
/// already run on their own threads get a moment to finish. A file is replaced
/// in one step, so none is half written even if the disk takes longer.
fn now() -> ! {
    crate::storage::wait_for_saves(Duration::from_secs(2));
    eprintln!("A script could not be stopped, so M*st ended without saving.");
    let children = CHILDREN.lock().unwrap_or_else(PoisonError::into_inner);
    #[cfg(unix)]
    {
        use rustix::process::{getpid, kill_process, Pid, Signal};
        for pid in children.iter().filter_map(|id| Pid::from_raw(*id as i32)) {
            let _ = kill_process(pid, Signal::KILL);
        }
        // exit() flushes the C streams and waits if the script holds one.
        thread::spawn(|| {
            thread::sleep(Duration::from_secs(1));
            let _ = kill_process(getpid(), Signal::KILL);
        });
        std::process::exit(0)
    }
    #[cfg(windows)]
    {
        use windows_sys::Win32::{
            Foundation::CloseHandle,
            System::Threading::{GetCurrentProcess, OpenProcess, TerminateProcess, PROCESS_TERMINATE},
        };
        for id in children.iter() {
            // SAFETY: the handle is checked and closed, and `Child` is kept
            // next to a handle that reserves this number.
            unsafe {
                let child = OpenProcess(PROCESS_TERMINATE, 0, *id);
                if !child.is_null() {
                    TerminateProcess(child, 1);
                    CloseHandle(child);
                }
            }
        }
        // ExitProcess waits for the loader lock, which the script may hold.
        // SAFETY: ends this process and touches no memory.
        unsafe { TerminateProcess(GetCurrentProcess(), 0) };
        std::process::abort()
    }
}
