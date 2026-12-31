//! Tells the connection manager and the tab strips that something changed, so that their pages
//! need not ask. A request from a page wakes three processes, this look around only one.
use super::{relay, tab_views, tabs::Tabs, Launcher};
use std::{fs, sync::atomic::Ordering, thread, time::Duration};
use tauri::{AppHandle, Manager};

const EVERY: Duration = Duration::from_millis(400);

pub fn start(app: AppHandle) {
    thread::spawn(move || {
        let mut theme = None;
        let mut asked = false;
        loop {
            thread::sleep(EVERY);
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
