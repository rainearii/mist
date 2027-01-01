//! Native tab hosts. Call from worker threads, including from the close callback.
use super::{
    tab_gap::{self, Gap, Hole},
    tab_panes::{Area, Divider, Place, Plan, Sizes},
};
use crate::{game_window, own_windows};
use std::{
    collections::{HashMap, HashSet},
    path::PathBuf,
    sync::{mpsc, Arc, Mutex},
    thread,
};
use tauri::{
    webview::{NewWindowResponse, PageLoadEvent},
    AppHandle, LogicalSize, Manager, PhysicalPosition, PhysicalSize, Rect, Url, Webview, WebviewBuilder, WebviewUrl,
    Window, WindowBuilder, WindowEvent,
};

const STRIP: f64 = 36.;

fn host(app: &AppHandle, group: &str) -> Result<Window, String> {
    app.get_window(&format!("tabs-{group}"))
        .ok_or_else(|| "Game window unavailable".into())
}

fn game(app: &AppHandle, id: &str) -> Result<Webview, String> {
    app.get_webview(&format!("game-{id}"))
        .ok_or_else(|| "Game tab unavailable".into())
}

fn error(e: tauri::Error) -> String {
    e.to_string()
}

/// The height of the strip in screen pixels, rounded once so that fractional scaling leaves no gap.
fn edge(scale: f64) -> u32 {
    (STRIP * scale).round() as u32
}

fn row(size: PhysicalSize<u32>, top: u32, height: u32) -> Rect {
    Rect {
        position: PhysicalPosition::new(0, top as i32).into(),
        size: PhysicalSize::new(size.width.max(1), height.max(1)).into(),
    }
}

/// The strip lies at the top, or over the page that left room for it at `gap`.
fn strip_place(size: PhysicalSize<u32>, scale: f64, gap: Option<u32>) -> Rect {
    // Whatever a page says, its strip stays within reach.
    row(size, gap.unwrap_or(0).min(size.height / 2), edge(scale))
}

/// A game that has the window to itself: all of it, unless a `strip` shows and its page leaves no `room` for it.
fn game_place(size: PhysicalSize<u32>, scale: f64, strip: bool, room: bool) -> Rect {
    let top = if strip && !room { edge(scale) } else { 0 };
    row(size, top, size.height.saturating_sub(top))
}

/// The area that games side by side share.
fn area(size: PhysicalSize<u32>, scale: f64) -> Area {
    let top = edge(scale);
    Area {
        top,
        width: size.width,
        height: size.height.saturating_sub(top),
        scale,
    }
}

fn rect([left, top, width, height]: Place) -> Rect {
    Rect {
        position: PhysicalPosition::new(left as i32, top as i32).into(),
        size: PhysicalSize::new(width, height).into(),
    }
}

fn layout(window: &Window, size: PhysicalSize<u32>, scale: f64) {
    if size.width == 0 || size.height == 0 {
        return;
    }
    let shown = shown(window);
    let plan = plan(window, area(size, scale), shown.len());
    for view in window.webviews() {
        let label = view.label();
        if label.starts_with("strip-") {
            let gap = gap(window);
            let _ = view.set_bounds(if shown.len() > 1 {
                // It also draws the dividers, so it lies behind the games: `holes` leaves only what they leave.
                row(size, 0, size.height)
            } else {
                strip_place(size, scale, gap.as_ref().map(|gap| gap.top))
            });
            let _ = tab_gap::raise(&view, holes(window));
            continue;
        }
        let Some(id) = label.strip_prefix("game-") else {
            continue;
        };
        let place = shown.iter().position(|entry| entry == id);
        let _ = view.set_bounds(match place {
            Some(index) if shown.len() > 1 => rect(plan.games[index]),
            _ => game_place(size, scale, has_strip(window), has_room(window, id)),
        });
    }
}

/// Runs on Tauri's main thread, so that of two changes at once the last one stays.
fn arrange(window: &Window) -> tauri::Result<()> {
    let (tx, rx) = mpsc::channel();
    let target = window.clone();
    window.run_on_main_thread(move || {
        let _ = tx.send(arrange_here(&target));
    })?;
    // Without an answer the app is ending.
    rx.recv().unwrap_or(Ok(()))
}

fn arrange_here(window: &Window) -> tauri::Result<()> {
    let (size, scale) = (window.inner_size()?, window.scale_factor()?);
    layout(window, size, scale);
    if let Some(strip) = window.webviews().iter().find(|view| view.label().starts_with("strip-")) {
        if has_strip(window) {
            strip.show()?;
            // It may have come below the games.
            tab_gap::raise(strip, holes(window))?;
        } else {
            strip.hide()?;
        }
    }
    Ok(())
}

/// What is on screen per window. Resizing runs on Tauri's main thread, which must
/// not wait for the tab layout, so it reads this copy. Never hold it across a window call.
#[derive(Default)]
pub struct Shown(Mutex<Screen>);

#[derive(Default)]
struct Screen {
    /// The games of each window.
    games: HashMap<String, Vec<String>>,
    /// How many tabs each window has, also those not on screen.
    tabs: HashMap<String, usize>,
    /// Where each game page left room for the strip. Without it, the strip lies above the page.
    gaps: HashMap<String, Gap>,
    /// Windows whose strip asks the player something. Nothing may cover that.
    asking: HashSet<String>,
    /// How the player divided each window between games side by side, and what that comes to now.
    sizes: HashMap<String, Sizes>,
    plans: HashMap<String, Plan>,
}

impl Screen {
    /// One tab needs no strip, unless the strip has something to say.
    fn strip(&self, window: &str) -> bool {
        self.tabs.get(window).is_some_and(|count| *count > 1) || self.asking.contains(window)
    }

    /// The room in the page that has `window` to itself.
    fn gap(&self, window: &str) -> Option<&Gap> {
        match self.games.get(window)?.as_slice() {
            [only] => self.gaps.get(only),
            _ => None,
        }
    }

    fn holes(&self, window: &str) -> Vec<Hole> {
        if self.games.get(window).is_some_and(|games| games.len() > 1) {
            let games = self.plans.get(window).map(|plan| plan.games.as_slice());
            return games
                .unwrap_or_default()
                .iter()
                .map(|place| place.map(|side| side as i32))
                .collect();
        }
        if self.asking.contains(window) {
            return Vec::new();
        }
        self.gap(window).map(|gap| gap.holes.clone()).unwrap_or_default()
    }
}

fn shown(window: &Window) -> Vec<String> {
    let all = window.state::<Shown>();
    let all = all.0.lock().unwrap();
    all.games.get(window.label()).cloned().unwrap_or_default()
}

fn plan(window: &Window, area: Area, count: usize) -> Plan {
    let state = window.state::<Shown>();
    let mut screen = state.0.lock().unwrap();
    let plan = screen.sizes.entry(window.label().into()).or_default().plan(area, count);
    screen.plans.insert(window.label().into(), plan.clone());
    super::pulse::ring(); // The strip shows the dividers.
    plan
}

/// The dividers between the games on screen.
pub fn dividers(app: &AppHandle, group: &str) -> Vec<Divider> {
    let state = app.state::<Shown>();
    let screen = state.0.lock().unwrap();
    let plan = screen.plans.get(&format!("tabs-{group}"));
    plan.map(|plan| plan.dividers.clone()).unwrap_or_default()
}

/// Moves a divider to `at`, a part of the window, or shares evenly without it.
pub fn divide(app: &AppHandle, group: &str, id: &str, at: Option<f64>) -> Result<(), String> {
    let window = host(app, group)?;
    let area = area(
        window.inner_size().map_err(error)?,
        window.scale_factor().map_err(error)?,
    );
    {
        let state = app.state::<Shown>();
        let mut screen = state.0.lock().unwrap();
        let count = screen.games.get(window.label()).map_or(0, Vec::len);
        // The arrangement can change during a drag. The next answer has the new dividers.
        if !screen
            .sizes
            .entry(window.label().into())
            .or_default()
            .set(area, count, id, at)
        {
            return Ok(());
        }
    }
    arrange(&window).map_err(error)
}

/// Keeps the sizes of this window for the next one.
pub fn keep_sizes(app: &AppHandle, group: &str) {
    let sizes = app
        .state::<Shown>()
        .0
        .lock()
        .unwrap()
        .sizes
        .get(&format!("tabs-{group}"))
        .cloned();
    let kept = sizes.map(|sizes| sizes.keep(&app.state::<super::Launcher>().directory));
    if let Some(Err(_)) = kept {
        crate::debug("Could not save the sizes of games side by side");
    }
}

fn gap(window: &Window) -> Option<Gap> {
    window.state::<Shown>().0.lock().unwrap().gap(window.label()).cloned()
}

fn holes(window: &Window) -> Vec<Hole> {
    window.state::<Shown>().0.lock().unwrap().holes(window.label())
}

fn has_strip(window: &Window) -> bool {
    window.state::<Shown>().0.lock().unwrap().strip(window.label())
}

/// Whether the strip of the window shows.
pub fn strip_shown(app: &AppHandle, group: &str) -> bool {
    host(app, group).is_ok_and(|window| has_strip(&window))
}

/// Notes how many tabs the window has. Returns whether that shows or hides its strip,
/// which happens at the next `activate` or `settle`.
pub fn count(app: &AppHandle, group: &str, tabs: usize) -> bool {
    let window = format!("tabs-{group}");
    let state = app.state::<Shown>();
    let mut screen = state.0.lock().unwrap();
    let before = screen.strip(&window);
    screen.tabs.insert(window.clone(), tabs);
    screen.strip(&window) != before
}

/// Shows or hides the strip. A strip that goes leaves the keyboard to `active`, the game on screen.
pub fn settle(app: &AppHandle, group: &str, active: &str) {
    let Ok(window) = host(app, group) else { return };
    let _ = arrange(&window);
    if has_strip(&window) {
        refresh_strip(app, group);
    } else if in_front(&window) {
        if let Ok(view) = game(app, active) {
            let _ = view.set_focus();
        }
    }
}

/// Whether the player is in this window. Never bring it forward because a tab closed by itself.
#[cfg(windows)]
fn in_front(window: &Window) -> bool {
    // The window itself loses the focus to the views inside it.
    // SAFETY: a plain query without arguments.
    let front = unsafe { windows::Win32::UI::WindowsAndMessaging::GetForegroundWindow() };
    window.hwnd().is_ok_and(|hwnd| hwnd == front)
}

#[cfg(not(windows))]
fn in_front(window: &Window) -> bool {
    window.is_focused().unwrap_or(false)
}

/// Has the strip read the tabs now.
pub fn refresh_strip(app: &AppHandle, group: &str) {
    if let Some(strip) = app.get_webview(&format!("strip-{group}")) {
        let _ = strip.eval("window.dispatchEvent(new Event('mist-refresh'))");
    }
}

fn has_room(window: &Window, id: &str) -> bool {
    window.state::<Shown>().0.lock().unwrap().gaps.contains_key(id)
}

/// Takes the report of the page in tab `id`, or forgets it when that page goes away.
fn set_gap(app: &AppHandle, id: &str, gap: Option<Gap>) {
    {
        let state = app.state::<Shown>();
        let mut screen = state.0.lock().unwrap();
        let old = match gap {
            Some(gap) => screen.gaps.insert(id.into(), gap.clone()).as_ref() == Some(&gap),
            None => screen.gaps.remove(id).is_none(),
        };
        if old {
            return;
        }
    }
    // Leave the page's own call first. The layout then reads the newest report.
    let (app, id) = (app.clone(), id.to_owned());
    tauri::async_runtime::spawn_blocking(move || {
        let main = app.clone();
        let _ = app.run_on_main_thread(move || {
            if let Ok(view) = game(&main, &id) {
                let _ = arrange(&view.window());
            }
        });
    });
}

/// Whether the strip of the window has a question or an error, which must stay readable. Call `settle` after it.
pub fn asking(app: &AppHandle, group: &str, on: bool) {
    let Ok(window) = host(app, group) else { return };
    {
        let state = app.state::<Shown>();
        let mut screen = state.0.lock().unwrap();
        let label = window.label().to_owned();
        if on {
            screen.asking.insert(label);
        } else {
            screen.asking.remove(&label);
        }
    }
}

fn fit(window: &Window) -> tauri::Result<()> {
    let Some(monitor) = window.current_monitor()?.or(window.primary_monitor()?) else {
        return Ok(());
    };
    let work = monitor.work_area();
    let outer = window.outer_size()?;
    let inner = window.inner_size()?;
    let (x, width) = crate::fit_axis(work.position.x, work.size.width, outer.width, inner.width);
    let (y, height) = crate::fit_axis(work.position.y, work.size.height, outer.height, inner.height);
    // With room for the strip, which a second tab brings.
    let min = LogicalSize::new(360., 420. + STRIP).to_physical::<u32>(window.scale_factor()?);
    window.set_min_size(Some(PhysicalSize::new(min.width.min(width), min.height.min(height))))?;
    window.set_size(PhysicalSize::new(width, height))?;
    window.set_position(PhysicalPosition::new(x, y))
}

/// Opens a tab window with only its strip, hidden until there is something in it. `on_close` runs instead of closing the window.
pub fn create(app: &AppHandle, group: &str, on_close: impl Fn() + Send + Sync + 'static) -> Result<(), String> {
    // The strip is launcher UI. Share its theme storage, keeping game views isolated.
    let state = app.state::<super::Launcher>();
    let launcher_data = crate::webview_directory(state.portable.then_some(state.directory.as_path()), "launcher")
        .map_err(|e| e.to_string())?;
    let window = WindowBuilder::new(app, format!("tabs-{group}"))
        .visible(false)
        .title(crate::title_name())
        .inner_size(1152., 800. + STRIP)
        .build()
        .map_err(error)?;
    let sizes = Sizes::read(&state.directory);
    app.state::<Shown>()
        .0
        .lock()
        .unwrap()
        .sizes
        .insert(window.label().into(), sizes);
    let target = window.clone();
    let group_name = group.to_owned();
    let close = Arc::new(on_close);
    window.on_window_event(move |event| match event {
        WindowEvent::CloseRequested { api, .. } => {
            api.prevent_close();
            let close = close.clone();
            thread::spawn(move || close());
        }
        WindowEvent::Resized(size) => {
            if let Ok(scale) = target.scale_factor() {
                layout(&target, *size, scale);
            }
        }
        WindowEvent::ScaleFactorChanged {
            scale_factor,
            new_inner_size,
            ..
        } => {
            layout(&target, *new_inner_size, *scale_factor);
            let (app, group) = (target.app_handle().clone(), group_name.clone());
            thread::spawn(move || super::tabs::rescaled(&app, &group));
        }
        _ => {}
    });

    let setup = || -> tauri::Result<()> {
        if fit(&window).is_err() {
            crate::debug("Monitor work area unavailable, using system placement");
        }
        let strip = WebviewBuilder::new(format!("strip-{group}"), WebviewUrl::App("tabs.html".into()))
            .disable_drag_drop_handler()
            // The keys of the browser would reload or print the strip.
            .browser_accelerator_keys(false)
            .on_navigation(|url| {
                matches!(
                    (url.scheme(), url.host_str()),
                    ("tauri", Some("localhost")) | ("http" | "https", Some("tauri.localhost"))
                ) && url.path() == "/tabs.html"
                    && url.port().is_none()
            })
            .on_new_window(|_, _| NewWindowResponse::Deny);
        let strip = if let Some(data) = launcher_data {
            strip.data_directory(data)
        } else {
            strip
        };
        let rect = strip_place(window.inner_size()?, window.scale_factor()?, None);
        let strip = window.add_child(strip, rect.position, rect.size)?;
        strip.hide()?;
        #[cfg(target_os = "linux")]
        {
            let window = window.clone();
            tab_gap::prepare(&strip, move || holes(&window))?;
        }
        #[cfg(not(target_os = "linux"))]
        drop(strip);
        crate::show_new(window.clone())
    };
    if let Err(e) = setup() {
        let _ = window.destroy();
        return Err(error(e));
    }
    #[cfg(windows)]
    thread::spawn(move || {
        thread::sleep(std::time::Duration::from_millis(300));
        let target = window.clone();
        let _ = window.run_on_main_thread(move || {
            if target.is_visible().unwrap_or(false)
                && !target.is_minimized().unwrap_or(true)
                && !target.is_maximized().unwrap_or(true)
                && !target.is_fullscreen().unwrap_or(true)
            {
                if let Ok(hwnd) = target.hwnd() {
                    let _ = crate::fit_native_frame(hwnd);
                }
            }
        });
    });
    Ok(())
}

/// Adds a console view to the window, hidden until `activate`. It has no launcher commands, and may only show
/// the console at `url`.
pub fn attach(app: &AppHandle, group: &str, id: &str, url: Url, data: Option<PathBuf>) -> Result<(), String> {
    let window = host(app, group)?;
    let console = url.clone();
    let handle = app.clone();
    let tab = id.to_owned();
    let own_data = data.clone();
    let (loaded, loaded_tab) = (app.clone(), id.to_owned());
    let mut builder = WebviewBuilder::new(format!("game-{id}"), WebviewUrl::External(url))
        .incognito(true)
        .browser_accelerator_keys(false)
        .focused(false)
        .initialization_script(game_window::SCRIPT)
        .initialization_script(game_window::STAY)
        // Reuse the denied popup callback. The console has no launcher IPC.
        .initialization_script(
            r#"
            window.addEventListener("keydown", event => {
                // WebKitGTK has another name for Tab while Shift is down.
                const name = event.code === "Tab" ? "Tab" : event.key;
                if (!event.isTrusted || event.isComposing || event.repeat ||
                    !event.ctrlKey || event.altKey || event.metaKey ||
                    !(event.shiftKey ? ["F6","Tab"] : ["PageUp","PageDown","Tab"]).includes(name) ||
                    document.querySelector("dialog[open],input[type=password]:focus")) return;
                event.stopImmediatePropagation();
                event.preventDefault();
                const key = name !== "Tab" ? name : event.shiftKey ? "PageUp" : "PageDown";
                window.open("about:blank#mist-" + key, "_blank");
            }, true);
        "#,
        )
        .on_navigation(move |next| crate::may_navigate(Some(&console), next))
        // The page knew nothing of its window until now.
        .on_page_load(move |_, load| {
            let (app, tab) = (loaded.clone(), loaded_tab.clone());
            match load.event() {
                // The page that drew them is gone.
                PageLoadEvent::Started => {
                    set_gap(&app, &tab, None);
                    own_windows::close_all(&app, &format!("game-{tab}"));
                }
                PageLoadEvent::Finished => {
                    tauri::async_runtime::spawn_blocking(move || super::tabs::loaded(&app, &tab));
                }
            }
        })
        .on_new_window(move |url, features| {
            if let Some(answer) = own_windows::open(&handle, &format!("game-{tab}"), &url, features, own_data.clone()) {
                return answer;
            }
            if let Some(gap) = tab_gap::read(url.as_str()) {
                set_gap(&handle, &tab, Some(gap));
                return NewWindowResponse::Deny;
            }
            match url.as_str() {
                "about:blank#mist-PageUp"
                | "about:blank#mist-PageDown"
                | "about:blank#mist-F6"
                | game_window::CONNECTIONS
                | game_window::MOVE
                | game_window::ON_TOP
                | game_window::NOT_ON_TOP
                | game_window::PANE => {
                    let handle = handle.clone();
                    let tab = tab.clone();
                    tauri::async_runtime::spawn_blocking(move || {
                        super::tabs::shortcut(&handle, &tab, url.fragment().unwrap_or_default())
                    });
                }
                _ => {
                    crate::font_links::open(&url);
                }
            }
            NewWindowResponse::Deny
        });
    if let Some(data) = data {
        builder = builder.data_directory(data);
    }
    let rect = game_place(
        window.inner_size().map_err(error)?,
        window.scale_factor().map_err(error)?,
        has_strip(&window),
        false,
    );
    let view = window
        .add_child(builder, rect.position, rect.size)
        .map_err(|_| "Could not open the console tab".to_string())?;
    if let Err(e) = view.hide() {
        let _ = view.close();
        return Err(error(e));
    }
    #[cfg(target_os = "linux")]
    own_windows::allow(&view).map_err(error)?;
    Ok(())
}

/// Moves the keyboard focus from the game to the tab strip.
pub fn focus_strip(app: &AppHandle, group: &str) -> Result<(), String> {
    let strip = app
        .get_webview(&format!("strip-{group}"))
        .ok_or_else(|| "Tab strip unavailable".to_string())?;
    strip.set_focus().map_err(error)?;
    strip
        .eval("window.dispatchEvent(new Event('mist-focus-strip'))")
        .map_err(error)
}

/// Shows the tabs in `together`, hides the others of the window, brings the window to the
/// front and gives `id`, one of those shown, the keyboard.
pub fn activate(app: &AppHandle, group: &str, id: &str, together: &[String]) -> Result<(), String> {
    let window = host(app, group)?;
    let selected = game(app, id)?;
    let views = together
        .iter()
        .map(|entry| game(app, entry))
        .collect::<Result<Vec<_>, _>>()?;
    if views
        .iter()
        .chain([&selected])
        .any(|view| view.window().label() != window.label())
    {
        return Err("Tab belongs to another window".into());
    }
    app.state::<Shown>()
        .0
        .lock()
        .unwrap()
        .games
        .insert(window.label().into(), together.to_vec());
    arrange(&window).map_err(error)?;
    for view in &views {
        view.show().map_err(error)?;
    }
    for view in window.webviews() {
        if view.label().starts_with("game-") && !views.iter().any(|shown| shown.label() == view.label()) {
            view.hide().map_err(error)?;
        }
    }
    // A view that was just shown may lie above the strip.
    arrange(&window).map_err(error)?;
    window.unminimize().map_err(error)?;
    crate::raise(&window).map_err(error)?;
    selected.set_focus().map_err(error)
}

/// Brings the window forward even if the player is in another program.
pub fn force(app: &AppHandle, group: &str) {
    if let Ok(window) = host(app, group) {
        let _ = window.set_focus();
    }
}

/// Whether the player is in the window `group`.
pub fn in_front_of(app: &AppHandle, group: &str) -> bool {
    host(app, group).is_ok_and(|window| in_front(&window))
}

/// Tells the pages on screen how their window stands. `others` is whether there are more windows with tabs.
pub fn tell(app: &AppHandle, active: &str, together: &[String], on_top: bool, others: bool) {
    for id in together {
        let pane = match (together.len() > 1, id == active) {
            (false, _) => "",
            (true, true) => "active",
            (true, false) => "other",
        };
        if let Ok(view) = game(app, id) {
            // Games next to each other share the strip above them.
            let tabs = match (pane, view.window().scale_factor()) {
                ("", Ok(scale)) if has_strip(&view.window()) => edge(scale),
                _ => 0,
            };
            game_window::tell(&view, on_top, pane, tabs, Some(others));
        }
    }
}

/// Keeps the window above those of other programs, or no longer.
pub fn keep_on_top(app: &AppHandle, group: &str, on: bool) -> Result<(), String> {
    host(app, group)?.set_always_on_top(on).map_err(error)
}

/// Moves a console view to another window without reloading it. A failed move is undone.
pub fn transfer(app: &AppHandle, id: &str, from: &str, to: &str) -> Result<(), String> {
    let source = host(app, from)?;
    let destination = host(app, to)?;
    let view = game(app, id)?;
    // Wry locks the dispatcher window ID during reparent. Run the move on
    // the UI thread so a simultaneous resize cannot wait on that lock.
    let (tx, rx) = mpsc::channel();
    app.run_on_main_thread(move || {
        let _ = tx.send(move_view(view, source, destination));
    })
    .map_err(error)?;
    rx.recv().map_err(|_| "Tab transfer interrupted".to_string())?
}

fn move_view(view: Webview, source: Window, destination: Window) -> Result<(), String> {
    if view.window().label() != source.label() {
        return Err("Tab belongs to another window".into());
    }
    if source.label() == destination.label() {
        return Ok(());
    }
    let place = |window: &Window| {
        let room = view
            .label()
            .strip_prefix("game-")
            .is_some_and(|id| has_room(window, id));
        Ok(game_place(
            window.inner_size()?,
            window.scale_factor()?,
            has_strip(window),
            room,
        ))
    };
    let old = place(&source).map_err(error)?;
    let new = place(&destination).map_err(error)?;
    if let Err(e) = view.reparent(&destination).and_then(|_| view.set_bounds(new)) {
        // Tauri changes its recorded parent even if the native move fails.
        if let Err(rollback) = view.reparent(&source).and_then(|_| view.set_bounds(old)) {
            return Err(format!("Tab transfer failed ({e}) and rollback failed ({rollback})"));
        }
        return Err(error(e));
    }
    Ok(())
}

/// Closes the console view and its separate windows. The client process is stopped separately.
pub fn remove(app: &AppHandle, id: &str) -> Result<(), String> {
    own_windows::close_all(app, &format!("game-{id}"));
    app.state::<Shown>().0.lock().unwrap().gaps.remove(id);
    game(app, id)?.close().map_err(error)
}

/// Closes the window without asking its close callback.
pub fn destroy(app: &AppHandle, group: &str) -> Result<(), String> {
    let window = host(app, group)?;
    {
        let state = app.state::<Shown>();
        let mut screen = state.0.lock().unwrap();
        screen.games.remove(window.label());
        screen.tabs.remove(window.label());
        screen.asking.remove(window.label());
        screen.sizes.remove(window.label());
        screen.plans.remove(window.label());
    }
    window.destroy().map_err(error)
}

/// Grows or shrinks the window by `delta` within the monitor. Does nothing while it is maximized, full
/// screen or minimized.
pub fn resize(app: &AppHandle, group: &str, delta: (i32, i32)) -> Result<(), String> {
    let window = host(app, group)?;
    if window.is_maximized().map_err(error)?
        || window.is_fullscreen().map_err(error)?
        || window.is_minimized().map_err(error)?
    {
        return Ok(());
    }
    let Some(monitor) = window.current_monitor().map_err(error)? else {
        return Ok(());
    };
    let scale = window.scale_factor().map_err(error)?;
    let inner = window.inner_size().map_err(error)?;
    let outer = window.outer_size().map_err(error)?;
    let work = monitor.work_area().size;
    let available = PhysicalSize::new(
        work.width.saturating_sub(outer.width.saturating_sub(inner.width)),
        work.height.saturating_sub(outer.height.saturating_sub(inner.height)),
    );
    let mut current = inner.to_logical::<f64>(scale);
    let mut limit = available.to_logical::<f64>(scale);
    let strip = if has_strip(&window) { STRIP } else { 0. };
    current.height -= strip;
    limit.height -= strip;
    let mut target = crate::target_size(current, limit, delta);
    if current != target {
        target.height += strip;
        window.set_size(target).map_err(error)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn span(rect: Rect) -> (i32, u32) {
        (
            rect.position.to_physical::<i32>(1.).y,
            rect.size.to_physical::<u32>(1.).height,
        )
    }

    #[test]
    fn a_page_with_room_for_the_strip_fills_the_window() {
        let size = PhysicalSize::new(1000, 736);
        assert_eq!(span(game_place(size, 1., true, false)), (36, 700));
        assert_eq!(span(game_place(size, 1., true, true)), (0, 736));
        // Without a strip, whether or not the page has heard of that yet.
        assert_eq!(span(game_place(size, 1., false, false)), (0, 736));
        assert_eq!(span(game_place(size, 1., false, true)), (0, 736));
        assert_eq!(span(strip_place(size, 1.5, None)), (0, 54));
        assert_eq!(span(strip_place(size, 1.5, Some(57))), (57, 54));
        // It cannot send the tabs out of reach.
        assert_eq!(span(strip_place(size, 1., Some(60000))), (368, 36));
    }

    #[test]
    fn the_strip_shows_for_two_tabs_or_a_question() {
        let mut screen = Screen::default();
        assert!(!screen.strip("w"));
        screen.tabs.insert("w".into(), 1);
        assert!(!screen.strip("w"));
        screen.asking.insert("w".into());
        assert!(screen.strip("w"));
        assert!(!screen.strip("other"));
        screen.asking.clear();
        assert!(!screen.strip("w"));
        // Also while only one of them is on screen.
        screen.games.insert("w".into(), vec!["a".into()]);
        screen.tabs.insert("w".into(), 2);
        assert!(screen.strip("w"));
    }

    #[test]
    fn only_a_game_on_its_own_moves_or_covers_the_strip() {
        let gap = Gap {
            top: 57,
            holes: vec![[4, 0, 200, 36]],
        };
        let mut screen = Screen::default();
        screen.gaps.insert("a".into(), gap.clone());
        assert_eq!(screen.gap("w"), None);
        screen.games.insert("w".into(), vec!["a".into()]);
        assert_eq!(screen.gap("w"), Some(&gap));
        assert_eq!(screen.holes("w"), gap.holes);
        // The question before closing the window stays readable.
        screen.asking.insert("w".into());
        assert_eq!(screen.gap("w"), Some(&gap));
        assert!(screen.holes("w").is_empty());
        screen.asking.clear();
        screen.games.insert("w".into(), vec!["a".into(), "b".into()]);
        assert_eq!(screen.gap("w"), None);
        assert!(screen.holes("w").is_empty());
        screen.games.insert("w".into(), vec!["b".into()]);
        assert_eq!(screen.gap("w"), None);
    }

    #[test]
    fn games_side_by_side_lie_over_the_strip_even_with_a_question() {
        let mut screen = Screen::default();
        screen.games.insert("w".into(), vec!["a".into(), "b".into()]);
        let plan = Sizes::default().plan(area(PhysicalSize::new(1000, 736), 1.), 2);
        screen.plans.insert("w".into(), plan);
        let holes = [[0, 36, 497, 700], [503, 36, 497, 700]];
        assert_eq!(screen.holes("w"), holes);
        screen.asking.insert("w".into());
        assert_eq!(screen.holes("w"), holes);
        // One of them on its own.
        screen.games.insert("w".into(), vec!["b".into()]);
        assert!(screen.holes("w").is_empty());
    }
}
