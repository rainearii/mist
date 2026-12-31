//! Desktop windows for the script windows and map views a player moves out of a game.
//!
//! The game page opens an empty `about:blank` window and draws into it, so the window has
//! no address, no token and no launcher commands of its own. Only the exact request below
//! gets a window. Every other popup of a page stays denied, and a separate window may not
//! open or show anything else. See `ui/own-window.ts` for the page's half.
use std::{
    path::PathBuf,
    sync::atomic::{AtomicU32, Ordering},
    thread,
    time::Duration,
};
use tauri::{
    webview::{NewWindowFeatures, NewWindowResponse},
    AppHandle, LogicalSize, Manager, PhysicalPosition, PhysicalSize, Url, WebviewUrl, WebviewWindow,
    WebviewWindowBuilder, WindowEvent, Wry,
};

/// Per game, as in `ui/own-window.ts`.
const MOST: usize = 8;
const LARGEST: i32 = 65535;

/// What the page asks for: its number for the window, whether the player just asked for it,
/// the logical inner size and, for a remembered one, the physical place on the desktop.
#[derive(Debug, PartialEq)]
struct Request {
    number: i32,
    focus: bool,
    size: (i32, i32),
    at: Option<(i32, i32)>,
}

fn request(url: &Url) -> Option<Request> {
    let text = url.as_str().strip_prefix("about:blank#mist-window=")?;
    if text.len() > 48 {
        return None;
    }
    let parts: Vec<i32> = text.split(',').map(|part| part.parse().ok()).collect::<Option<_>>()?;
    let (number, focus, size, at) = match parts[..] {
        [number, focus, w, h] => (number, focus, (w, h), None),
        [number, focus, w, h, x, y] => (number, focus, (w, h), Some((x, y))),
        _ => return None,
    };
    let valid = (1..=MOST as i32).contains(&number)
        && (0..=1).contains(&focus)
        && [size.0, size.1].iter().all(|side| (1..=LARGEST).contains(side))
        && at.is_none_or(|(x, y)| [x, y].iter().all(|v| (-LARGEST..=LARGEST).contains(v)));
    valid.then_some(Request {
        number,
        focus: focus == 1,
        size,
        at,
    })
}

#[derive(Debug, PartialEq)]
enum Step {
    Stay,
    Close,
    Main,
    Show,
    Refuse,
}

/// A separate window only ever shows its empty page. The page asks for the rest with
/// addresses that are never loaded.
fn step(url: &Url) -> Step {
    if url.scheme() != "about" || url.path() != "blank" {
        return Step::Refuse;
    }
    match url.query() {
        None => Step::Stay,
        Some("mist-close") => Step::Close,
        Some("mist-main") => Step::Main,
        Some("mist-show") => Step::Show,
        Some(_) => Step::Refuse,
    }
}

/// Scripts choose these titles, so each one ends with the program's name.
fn title(text: &str, name: &str) -> String {
    let text: String = text.chars().filter(|c| !c.is_control()).take(200).collect();
    match text.trim() {
        "" | "about:blank" => name.into(),
        text => format!("{text} - {name}"),
    }
}

/// The part of a monitor that windows may use, in physical pixels.
#[derive(Clone, Copy)]
struct Screen {
    left: i32,
    top: i32,
    width: i32,
    height: i32,
    scale: f64,
}

/// Where the window goes, as its outer position and inner size: on the screen that shows
/// most of the place asked for, else on the first one, and never past its edges.
fn fit(screens: &[Screen], at: (i32, i32), size: (i32, i32), frame: (u32, u32)) -> Option<(i32, i32, u32, u32)> {
    let outer = |screen: &Screen| {
        let side = |logical: i32, frame: u32| (f64::from(logical) * screen.scale).round() as i32 + frame as i32;
        (side(size.0, frame.0), side(size.1, frame.1))
    };
    let shared = |start: i32, length: i32, low: i32, extent: i32| {
        i64::from((start + length).min(low + extent) - start.max(low)).max(0)
    };
    let overlap = |screen: &Screen| {
        let (width, height) = outer(screen);
        shared(at.0, width, screen.left, screen.width) * shared(at.1, height, screen.top, screen.height)
    };
    let mut best = screens.first()?;
    for screen in screens {
        if overlap(screen) > overlap(best) {
            best = screen;
        }
    }
    let (width, height) = outer(best);
    let (x, width) = crate::visible_axis(at.0, at.0 + width, best.left, best.left + best.width);
    let (y, height) = crate::visible_axis(at.1, at.1 + height, best.top, best.top + best.height);
    let inner = |length: i32, frame: u32| (length as u32).saturating_sub(frame).max(1);
    Some((x, y, inner(width, frame.0), inner(height, frame.1)))
}

fn screens(app: &AppHandle) -> Vec<Screen> {
    let primary = app.primary_monitor().ok().flatten();
    primary
        .into_iter()
        .chain(app.available_monitors().unwrap_or_default())
        .map(|monitor| {
            let work = monitor.work_area();
            Screen {
                left: work.position.x,
                top: work.position.y,
                width: work.size.width as i32,
                height: work.size.height as i32,
                scale: monitor.scale_factor(),
            }
        })
        .collect()
}

fn put(window: &WebviewWindow, at: (i32, i32), size: (i32, i32)) -> tauri::Result<()> {
    let (outer, inner) = (window.outer_size()?, window.inner_size()?);
    let frame = (
        outer.width.saturating_sub(inner.width),
        outer.height.saturating_sub(inner.height),
    );
    if let Some((x, y, width, height)) = fit(&screens(window.app_handle()), at, size, frame) {
        // First the place: another screen may have another scale.
        window.set_position(PhysicalPosition::new(x, y))?;
        window.set_size(PhysicalSize::new(width, height))?;
    }
    Ok(())
}

fn prefix(owner: &str) -> String {
    format!("own:{owner}:")
}

fn of(app: &AppHandle, owner: &str) -> Vec<WebviewWindow> {
    let prefix = prefix(owner);
    let all = app.webview_windows().into_iter();
    all.filter(|(label, _)| label.starts_with(&prefix))
        .map(|(_, window)| window)
        .collect()
}

/// Closes the separate windows of the game shown in the view `owner`.
pub fn close_all(app: &AppHandle, owner: &str) {
    for window in of(app, owner) {
        let _ = window.destroy();
    }
}

fn tell(app: &AppHandle, owner: &str, detail: &[i32]) {
    if let Some(page) = app.get_webview(owner) {
        let _ = page.eval(format!(
            "window.dispatchEvent(new CustomEvent('mist-own-window',{{detail:{detail:?}}}))"
        ));
    }
}

fn report(window: &WebviewWindow, owner: &str, number: i32) -> tauri::Result<()> {
    if !window.is_visible()? || window.is_minimized()? {
        return Ok(());
    }
    let at = window.outer_position()?;
    let size: LogicalSize<i32> = window.inner_size()?.to_logical(window.scale_factor()?);
    tell(
        window.app_handle(),
        owner,
        &[number, at.x, at.y, size.width, size.height],
    );
    Ok(())
}

/// Lets the page in `view` open its remembered windows without a click, as WebView2 already
/// does. `open` still decides about each of them.
#[cfg(target_os = "linux")]
pub fn allow(view: &tauri::Webview) -> tauri::Result<()> {
    use webkit2gtk::{SettingsExt, WebViewExt};
    view.with_webview(|view| {
        if let Some(settings) = view.inner().settings() {
            settings.set_javascript_can_open_windows_automatically(true);
        }
    })
}

/// Opens the window that the page in the view `owner` asks for. `None` when `url` is no such
/// request. Runs inside the page's own call, which needs the window at once.
pub fn open(
    app: &AppHandle,
    owner: &str,
    url: &Url,
    features: NewWindowFeatures,
    data: Option<PathBuf>,
) -> Option<NewWindowResponse<Wry>> {
    static SERIAL: AtomicU32 = AtomicU32::new(0);
    let wanted = request(url)?;
    if of(app, owner).len() >= MOST {
        return Some(NewWindowResponse::Deny);
    }
    let label = format!("{}{}", prefix(owner), SERIAL.fetch_add(1, Ordering::Relaxed));
    // Exactly this address: the page's own navigation fills the window.
    let blank = WebviewUrl::External(Url::parse("about:blank").unwrap());
    let (handle, home, own) = (app.clone(), owner.to_owned(), label.clone());
    let mut builder = WebviewWindowBuilder::new(app, &label, blank)
        .window_features(features)
        .incognito(true)
        .browser_accelerator_keys(false)
        .visible(false)
        .focused(wanted.focus)
        .title(crate::title_name())
        .inner_size(wanted.size.0.into(), wanted.size.1.into())
        .initialization_script(crate::game_window::STAY)
        .on_document_title_changed(|window, text| {
            let _ = window.set_title(&title(&text, crate::title_name()));
        })
        .on_new_window(|_, _| NewWindowResponse::Deny)
        .on_navigation(move |url| {
            let step = step(url);
            if step == Step::Stay {
                return true;
            }
            let (app, home, own) = (handle.clone(), home.clone(), own.clone());
            // A window must not go away inside its own callback.
            tauri::async_runtime::spawn_blocking(move || {
                let _ = act(&app, &home, &own, step);
            });
            false
        });
    if let Some(data) = data {
        builder = builder.data_directory(data);
    }
    let Ok(window) = builder.build() else {
        crate::debug("Could not open a separate window");
        return Some(NewWindowResponse::Deny);
    };
    let (target, home, number) = (window.clone(), owner.to_owned(), wanted.number);
    window.on_window_event(move |event| match event {
        WindowEvent::Moved(_) | WindowEvent::Resized(_) => {
            let _ = report(&target, &home, number);
        }
        // The page takes its contents back first. It then asks to close the window.
        WindowEvent::CloseRequested { api, .. } => {
            api.prevent_close();
            let _ = target.hide();
            tell(target.app_handle(), &home, &[number]);
            let target = target.clone();
            thread::spawn(move || {
                thread::sleep(Duration::from_secs(1));
                let _ = target.destroy();
            });
        }
        _ => {}
    });
    // A new one starts near the game's window.
    let near = || {
        let at = app.get_webview(owner)?.window().outer_position().ok()?;
        Some((at.x + 40, at.y + 40))
    };
    let at = wanted.at.or_else(near).unwrap_or_default();
    let shown = put(&window, at, wanted.size)
        .and_then(|_| window.show())
        // Its frame is only known for certain now.
        .and_then(|_| put(&window, at, wanted.size));
    if shown.is_err() {
        crate::debug("Could not place a separate window");
    }
    if wanted.focus {
        let _ = window.set_focus();
    }
    Some(NewWindowResponse::Create { window })
}

fn act(app: &AppHandle, owner: &str, own: &str, step: Step) -> tauri::Result<()> {
    let Some(window) = app.get_webview_window(own) else {
        return Ok(());
    };
    match step {
        Step::Close => window.destroy(),
        Step::Show => {
            window.unminimize()?;
            window.show()?;
            window.set_focus()
        }
        Step::Main => {
            let Some(page) = app.get_webview(owner) else {
                return Ok(());
            };
            page.window().unminimize()?;
            page.window().set_focus()?;
            page.set_focus()
        }
        Step::Stay | Step::Refuse => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn url(text: &str) -> Url {
        Url::parse(text).unwrap()
    }

    #[test]
    fn only_the_exact_request_opens_a_window() {
        assert_eq!(
            request(&url("about:blank#mist-window=3,1,400,300")),
            Some(Request {
                number: 3,
                focus: true,
                size: (400, 300),
                at: None
            })
        );
        assert_eq!(
            request(&url("about:blank#mist-window=8,0,400,300,-1900,20"))
                .unwrap()
                .at,
            Some((-1900, 20))
        );
        for bad in [
            "about:blank",
            "about:blank#mist-OnTop",
            "about:blank#mist-window=",
            "about:blank#mist-window=0,1,400,300",
            "about:blank#mist-window=9,1,400,300",
            "about:blank#mist-window=1,2,400,300",
            "about:blank#mist-window=1,1,0,300",
            "about:blank#mist-window=1,1,400,-300",
            "about:blank#mist-window=1,1,400,65536",
            "about:blank#mist-window=1,1,400,300,5",
            "about:blank#mist-window=1,1,400,300,5,70000",
            "about:blank#mist-window=1,1,400,300,5,-2147483648",
            "about:blank#mist-window=1,1,400,300,5,5,5",
            "about:blank#mist-window=1,1,400,300,https://example.org",
            "about:blank#mist-window=1,1,400,99999999999",
            "about:blank?x#mist-window=1,1,400,300",
            "https://example.org/#mist-window=1,1,400,300",
            "http://127.0.0.1:4000/#mist-window=1,1,400,300",
            "javascript:about:blank#mist-window=1,1,400,300",
        ] {
            assert_eq!(request(&url(bad)), None, "{bad}");
        }
    }

    #[test]
    fn a_separate_window_never_leaves_its_empty_page() {
        assert_eq!(step(&url("about:blank")), Step::Stay);
        assert_eq!(step(&url("about:blank#mist-window=1,1,400,300")), Step::Stay);
        assert_eq!(step(&url("about:blank?mist-close")), Step::Close);
        assert_eq!(step(&url("about:blank?mist-main")), Step::Main);
        assert_eq!(step(&url("about:blank?mist-show")), Step::Show);
        for other in [
            "about:blank?x",
            "about:srcdoc",
            "https://example.org/",
            "http://127.0.0.1:4000/",
            "file:///etc/passwd",
            "data:text/html,x",
            "javascript:alert(1)",
        ] {
            assert_eq!(step(&url(other)), Step::Refuse, "{other}");
        }
    }

    #[test]
    fn titles_are_short_and_name_the_program() {
        assert_eq!(title("Chat", "M*st"), "Chat - M*st");
        assert_eq!(title(" a\nb\u{7} ", "M*st"), "ab - M*st");
        assert_eq!(title("", "M*st"), "M*st");
        assert_eq!(title(&"x".repeat(5000), "M*st").chars().count(), 207);
    }

    const MAIN: Screen = Screen {
        left: 0,
        top: 0,
        width: 1920,
        height: 1040,
        scale: 1.,
    };
    const LEFT: Screen = Screen {
        left: -2560,
        top: 0,
        width: 2560,
        height: 1400,
        scale: 1.5,
    };

    #[test]
    fn windows_open_where_they_were() {
        assert_eq!(
            fit(&[MAIN, LEFT], (100, 50), (400, 300), (16, 39)),
            Some((100, 50, 400, 300))
        );
        // Sizes follow the scale of the screen the window is on.
        assert_eq!(
            fit(&[MAIN, LEFT], (-2000, 50), (400, 300), (16, 39)),
            Some((-2000, 50, 600, 450))
        );
    }

    #[test]
    fn windows_never_open_out_of_sight() {
        // The left screen is gone.
        assert_eq!(fit(&[MAIN], (-2000, 50), (400, 300), (16, 39)), Some((0, 50, 400, 300)));
        assert_eq!(
            fit(&[MAIN], (1900, 1030), (400, 300), (16, 39)),
            Some((1504, 701, 400, 300))
        );
        assert_eq!(
            fit(&[MAIN], (65535, -65535), (65535, 65535), (16, 39)),
            Some((0, 0, 1904, 1001))
        );
        assert_eq!(fit(&[], (0, 0), (400, 300), (0, 0)), None);
    }
}
