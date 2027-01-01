//! Tells the connection manager and the tab strips that something changed, so that their pages
//! need not ask. A request from a page wakes three processes, this look around only one.
use super::{relay, tab_views, tabs::Tabs, Launcher};
use std::{
    fs,
    sync::{atomic::Ordering, Condvar, Mutex},
    thread,
    time::{Duration, Instant},
};
use tauri::{AppHandle, Manager};

/// The shortest time between two looks around, for a game that changes its tab all the time.
const PAUSE: Duration = Duration::from_millis(400);
/// The longest one. Nothing rings for a theme that a game has picked.
const LOOK: Duration = Duration::from_secs(1);

static BELL: Bell = Bell(Mutex::new(false), Condvar::new());

struct Bell(Mutex<bool>, Condvar);

impl Bell {
    fn ring(&self) {
        *self.0.lock().unwrap() = true;
        self.1.notify_one();
    }

    /// Returns when it rings, or after LOOK. A look that began at `last` has its PAUSE in any case.
    fn wait(&self, last: Instant) {
        drop(
            self.1
                .wait_timeout_while(self.0.lock().unwrap(), LOOK, |rung| !*rung)
                .unwrap(),
        );
        thread::sleep(PAUSE.saturating_sub(last.elapsed()));
        *self.0.lock().unwrap() = false;
    }
}

/// Something changed that a page shows.
pub(super) fn ring() {
    BELL.ring();
}

pub fn start(app: AppHandle) {
    thread::spawn(move || {
        let mut theme = None;
        let mut asked = false;
        let mut last = Instant::now();
        loop {
            BELL.wait(last);
            last = Instant::now();
            let state = app.state::<Launcher>();
            // Games change this file too.
            let now = fs::read(state.theme_file()).ok();
            if now != theme {
                theme = now;
                for (label, page) in app.webviews() {
                    if label == "launcher" || label.starts_with("strip-") {
                        let _ = page.eval("window.dispatchEvent(new Event('mist-theme'))");
                    }
                }
            }
            // The page can leave a question for later, so this repeats until it is answered,
            // and once more to take an answered one off the screen.
            let asks = relay::waiting();
            let news = state.changes.load(Ordering::SeqCst) != state.told.load(Ordering::SeqCst);
            if asks || asked || news {
                if let Some(page) = app.get_webview("launcher") {
                    let _ = page.eval("window.dispatchEvent(new Event('mist-sessions'))");
                }
            }
            asked = asks;
            for group in app.state::<Tabs>().stale(&app) {
                tab_views::refresh_strip(&app, &group);
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_change_wakes_it_at_once_but_not_all_the_time() {
        let bell = Bell(Mutex::new(false), Condvar::new());
        let long_ago = Instant::now() - LOOK;
        let took = |last| {
            let start = Instant::now();
            bell.wait(last);
            start.elapsed()
        };
        bell.ring();
        assert!(took(long_ago) < PAUSE / 2);
        assert!(took(long_ago) >= LOOK, "one change wakes it once");
        bell.ring();
        assert!(took(Instant::now()) >= PAUSE - Duration::from_millis(5));
        thread::scope(|s| {
            s.spawn(|| {
                thread::sleep(Duration::from_millis(100));
                bell.ring();
            });
            assert!(took(long_ago) < LOOK / 2, "a change during the wait");
        });
    }
}
