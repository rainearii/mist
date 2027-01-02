//! Thin Tauri window for the authenticated loopback console. All connection,
//! script and package handling stays in the same executable as the CLI.
#![cfg_attr(windows, windows_subsystem = "windows")]

#[cfg(target_os = "linux")]
mod file_dialog;
mod font_links;
mod game_window;
mod launcher;
mod own_windows;
mod text_menu;
#[path = "../../crates/mud-client/src/user_environment.rs"]
mod user_environment;
use std::{
    env,
    ffi::OsString,
    io::{self, BufRead, BufReader, Read, Write},
    net::{SocketAddr, TcpStream},
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc::{sync_channel, RecvTimeoutError},
        Arc, Mutex, OnceLock,
    },
    thread,
    time::{Duration, Instant},
};
use tauri::{
    webview::{NewWindowResponse, PageLoadEvent},
    AppHandle, Manager, Url, WebviewUrl, WebviewWindowBuilder,
};

// Launcher utilities and the game host are console executables. Preserve
// inherited pipes (including the profile relay) without allocating a console.
fn background_command(program: impl AsRef<std::ffi::OsStr>) -> Command {
    let command = Command::new(program);
    #[cfg(windows)]
    let command = {
        use std::os::windows::process::CommandExt;
        let mut command = command;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
        command
    };
    command
}

// The optional debug window can disappear independently of the launcher.
// Never turn a closed or invalid stderr handle into a panic.
fn diagnostic(out: &mut impl Write, line: &str) {
    if [
        "Console:",
        "MudWindow:",
        "MudFocus:",
        "MudReady:",
        "MudTab:",
        "MudUnsaved:",
    ]
    .iter()
    .any(|marker| line.contains(marker))
        || (line.contains("127.0.0.1:") && line.contains("/#"))
    {
        return;
    }
    let _ = writeln!(out, "{line}");
}

fn debug(message: &'static str) {
    if env::var_os("MUD_DEBUG_CONSOLE_ACTIVE").is_some_and(|v| v == "1") {
        diagnostic(&mut io::stderr(), &format!("mist-desktop: {message}"));
    }
}

fn report_error(message: &str) {
    diagnostic(&mut io::stderr(), &format!("mist-desktop: {message}"));
    #[cfg(windows)]
    {
        use windows::{
            core::{w, HSTRING},
            Win32::UI::WindowsAndMessaging::{MessageBoxW, MB_ICONERROR, MB_OK},
        };
        // SAFETY: Both strings remain valid throughout the modal call.
        unsafe {
            let _ = MessageBoxW(None, &HSTRING::from(message), w!("M*st"), MB_OK | MB_ICONERROR);
        }
    }
}

/// The name in the title of a window. A screen reader says "M star st" for M*st.
fn title_name() -> &'static str {
    #[cfg(windows)]
    {
        use windows_sys::Win32::UI::WindowsAndMessaging::{SystemParametersInfoW, SPI_GETSCREENREADER};
        let mut runs = 0i32;
        // SAFETY: This action writes one BOOL, for which `runs` has room.
        let known = unsafe { SystemParametersInfoW(SPI_GETSCREENREADER, 0, (&raw mut runs).cast(), 0) };
        if known != 0 && runs != 0 {
            return "Mist";
        }
    }
    "M*st"
}

fn client_path() -> io::Result<PathBuf> {
    if let Some(path) = env::var_os("MUD_CLIENT") {
        return Ok(PathBuf::from(path));
    }
    Ok(env::current_exe()?.with_file_name(format!("mist-client{}", env::consts::EXE_SUFFIX)))
}

// Accept only the exact URL format emitted by mist-client. Never print a
// rejected candidate, since the fragment may contain a valid session key.
fn console_url(line: &str) -> Option<Url> {
    let candidate = line.strip_prefix("Console: ")?;
    let (port, token) = candidate.strip_prefix("http://127.0.0.1:")?.split_once("/#")?;
    if token.len() != 64 || !token.bytes().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    let port = port.parse::<u16>().ok()?;
    if port == 0 || candidate != format!("http://127.0.0.1:{port}/#{token}") {
        return None;
    }
    Url::parse(candidate).ok()
}

fn start_url(stderr: &mut impl BufRead, key: &str, signed_in: impl FnMut()) -> io::Result<Option<Url>> {
    read_startup(stderr, &mut io::stderr(), key, signed_in)
}

#[cfg(windows)]
#[path = "../../crates/mud-client/src/passkey_error.rs"]
mod failure;

// `signed_in` runs when the client reports that no sign-in question is left.
fn read_startup(
    stderr: &mut impl BufRead,
    out: &mut impl Write,
    key: &str,
    mut signed_in: impl FnMut(),
) -> io::Result<Option<Url>> {
    for bytes in stderr.split(b'\n') {
        let bytes = bytes?;
        let text = String::from_utf8_lossy(&bytes);
        let line = text.trim_end_matches('\r');
        if line.starts_with("Console:") {
            return console_url(line)
                .map(Some)
                .ok_or_else(|| io::Error::other("invalid console address"));
        }
        if line.strip_prefix("MudReady: ") == Some(key) {
            signed_in();
            continue;
        }
        #[cfg(windows)]
        if let Some(message) = line.strip_prefix("mist-client: ") {
            use failure::*;
            if let Some(reason) = [
                NETWORK, TLS, SOCKET, LOCAL, PENDING, OPEN, PICK, CALLBACK, SITE, GAME, EXPIRED,
            ]
            .into_iter()
            .find(|s| *s == message)
            {
                return Err(io::Error::other(reason));
            }
        }
        diagnostic(out, line);
    }
    Ok(None)
}

// The event loop can exit the process directly. Stop the session explicitly
// on Exit, and also guard early returns before the window opens.
#[derive(Clone)]
struct Session {
    child: Arc<Mutex<Child>>,
    console: Arc<OnceLock<Url>>,
}

// Packages save their settings while the client closes.
const QUIT_TIME: Duration = Duration::from_secs(5);

impl Session {
    fn new(child: Child) -> Self {
        Self {
            child: Arc::new(Mutex::new(child)),
            console: Arc::default(),
        }
    }

    fn running(&self) -> bool {
        matches!(self.child.lock().unwrap().try_wait(), Ok(None))
    }

    // Ask first, so that scripts see the exit and the profile is saved. A
    // client that is still loading or does not answer is killed.
    fn stop(&self) {
        let end = Instant::now() + QUIT_TIME;
        if self.running() && self.console.get().is_some_and(|url| ask_to_quit(url).is_ok()) {
            while self.running() && Instant::now() < end {
                thread::sleep(Duration::from_millis(20));
            }
        }
        let mut child = self.child.lock().unwrap();
        if !matches!(child.try_wait(), Ok(Some(_))) {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

// Early returns must not leave a client running.
struct StopOnDrop(Session);

impl Drop for StopOnDrop {
    fn drop(&mut self) {
        self.0.stop();
    }
}

// The same request as the console's own Quit button.
fn ask_to_quit(console: &Url) -> io::Result<()> {
    let port = console.port().ok_or(io::ErrorKind::InvalidInput)?;
    let token = console.fragment().ok_or(io::ErrorKind::InvalidInput)?;
    let limit = Duration::from_secs(1);
    let mut socket = TcpStream::connect_timeout(&SocketAddr::from(([127, 0, 0, 1], port)), limit)?;
    socket.set_write_timeout(Some(limit))?;
    socket.set_read_timeout(Some(limit))?;
    let body = r#"{"type":"quit"}"#;
    let request = format!(
        "POST /input HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nAuthorization: Bearer {token}\r\n\
         Content-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    socket.write_all(request.as_bytes())?;
    // The client may exit before it replies. Only a refusal matters.
    let mut status = [0; 12];
    match socket.read_exact(&mut status) {
        Ok(()) if !status.starts_with(b"HTTP/1.") || status[9] != b'2' => Err(io::Error::other("quit refused")),
        _ => Ok(()),
    }
}

// Only the child pipe carries native requests. No IPC capabilities or
// navigation privileges are granted to the loopback page.
fn resize_delta(line: &str, key: &str) -> Option<(i32, i32)> {
    let body = line.strip_prefix("MudWindow: ")?.strip_prefix(key)?.strip_prefix(' ')?;
    let (width, height) = body.split_once(' ')?;
    let parse = |v: &str| v.parse::<i32>().ok().filter(|n| (-65535..=65535).contains(n));
    Some((parse(width)?, parse(height)?))
}

fn target_size(
    current: tauri::LogicalSize<f64>,
    work: tauri::LogicalSize<f64>,
    (dx, dy): (i32, i32),
) -> tauri::LogicalSize<f64> {
    tauri::LogicalSize::new(
        (current.width + f64::from(dx)).clamp(360., work.width.max(360.)),
        (current.height + f64::from(dy)).clamp(420., work.height.max(420.)),
    )
}

// Work areas and frame margins are physical pixels. Keep the entire
// decorated window on the same monitor, including negative desktop origins.
fn fit_axis(start: i32, available: u32, outer: u32, inner: u32) -> (i32, u32) {
    let frame = outer.saturating_sub(inner);
    let size = inner.min(available.saturating_sub(frame)).max(1);
    let offset = available.saturating_sub(size.saturating_add(frame)) / 2;
    (start.saturating_add(offset as i32), size)
}

// A hidden window may be moved or rescaled during the first show. Check
// the final decorated bounds once, without recentering a visible window.
fn visible_axis(start: i32, end: i32, low: i32, high: i32) -> (i32, i32) {
    let length = end.saturating_sub(start).clamp(1, high.saturating_sub(low).max(1));
    (start.clamp(low, high.saturating_sub(length).max(low)), length)
}

#[cfg(windows)]
fn check_placement(window: &tauri::WebviewWindow) -> Result<(), Box<dyn std::error::Error>> {
    if !window.is_visible()? || window.is_minimized()? || window.is_maximized()? || window.is_fullscreen()? {
        return Ok(());
    }
    fit_native_frame(window.hwnd()?)?;
    Ok(())
}

#[cfg(windows)]
fn fit_native_frame(hwnd: windows::Win32::Foundation::HWND) -> windows::core::Result<()> {
    use windows::Win32::{
        Foundation::RECT,
        Graphics::Gdi::{GetMonitorInfoW, MonitorFromWindow, MONITORINFO, MONITOR_DEFAULTTONEAREST},
        UI::WindowsAndMessaging::{GetWindowRect, SetWindowPos, SWP_NOACTIVATE, SWP_NOZORDER},
    };
    let mut rect = RECT::default();
    let mut info = MONITORINFO {
        cbSize: std::mem::size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    // SAFETY: On the window thread, both output buffers are live and
    // correctly sized. Neither call retains a pointer.
    unsafe {
        GetWindowRect(hwnd, &mut rect)?;
        let monitor = MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST);
        GetMonitorInfoW(monitor, &mut info).ok()?;
    }
    let work = info.rcWork;
    if work.left >= work.right || work.top >= work.bottom || rect.left >= rect.right || rect.top >= rect.bottom {
        return Ok(());
    }
    let (x, w) = visible_axis(rect.left, rect.right, work.left, work.right);
    let (y, h) = visible_axis(rect.top, rect.bottom, work.top, work.bottom);
    if (x, y, x + w, y + h) != (rect.left, rect.top, rect.right, rect.bottom) {
        // SAFETY: Use the live window handle and physical outer bounds
        // together so moving and resizing cannot undo each other.
        unsafe {
            SetWindowPos(hwnd, None, x, y, w, h, SWP_NOACTIVATE | SWP_NOZORDER)?;
        }
        debug("Adjusted visible window to monitor work area");
    }
    Ok(())
}

/// Whether a program was started with the wish that its window leaves the keyboard where it is.
#[cfg(windows)]
fn starts_quietly(info: &windows_sys::Win32::System::Threading::STARTUPINFOW) -> bool {
    use windows_sys::Win32::{
        System::Threading::STARTF_USESHOWWINDOW,
        UI::WindowsAndMessaging::{SW_MINIMIZE, SW_SHOWMINIMIZED, SW_SHOWMINNOACTIVE, SW_SHOWNA, SW_SHOWNOACTIVATE},
    };
    info.dwFlags & STARTF_USESHOWWINDOW != 0
        && [
            SW_MINIMIZE,
            SW_SHOWMINIMIZED,
            SW_SHOWMINNOACTIVE,
            SW_SHOWNA,
            SW_SHOWNOACTIVATE,
        ]
        .contains(&i32::from(info.wShowWindow))
}

/// Started with the wish to leave the keyboard alone, and the player has not come here since.
#[cfg(windows)]
static QUIET: AtomicBool = AtomicBool::new(false);

#[cfg(windows)]
fn still_quiet() -> bool {
    use windows_sys::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, GetWindowThreadProcessId};
    if QUIET.load(Ordering::Acquire) {
        let mut owner = 0;
        // SAFETY: Plain queries. `owner` stays 0 without such a window.
        unsafe { GetWindowThreadProcessId(GetForegroundWindow(), &mut owner) };
        if owner == std::process::id() {
            QUIET.store(false, Ordering::Release);
        }
    }
    QUIET.load(Ordering::Acquire)
}

/// Gives a window the keyboard, but on Windows not while the player is in another program:
/// `set_focus` of tao presses Alt to take it even then.
fn raise(window: &tauri::Window) -> tauri::Result<()> {
    #[cfg(windows)]
    {
        let window = window.clone();
        window.clone().run_on_main_thread(move || {
            if let (false, Ok(hwnd)) = (still_quiet(), window.hwnd()) {
                // SAFETY: The window is alive, and this is its own thread.
                unsafe { windows_sys::Win32::UI::WindowsAndMessaging::SetForegroundWindow(hwnd.0) };
            }
        })
    }
    #[cfg(not(windows))]
    window.set_focus()
}

/// Shows a new window. On Windows it only gets the keyboard if the player has not gone on in another
/// program: `set_focus` of tao presses Alt to take it even then.
fn show_new(window: tauri::Window) -> tauri::Result<()> {
    window.clone().run_on_main_thread(move || {
        #[cfg(windows)]
        {
            use windows_sys::Win32::{
                System::Threading::{GetStartupInfoW, STARTUPINFOW},
                UI::WindowsAndMessaging::{SetForegroundWindow, ShowWindow, SW_SHOWNOACTIVATE},
            };
            static FIRST: AtomicBool = AtomicBool::new(true);
            let mut info = STARTUPINFOW::default();
            // SAFETY: Windows fills in a structure of its own.
            unsafe { GetStartupInfoW(&mut info) };
            let quiet = starts_quietly(&info);
            if FIRST.swap(false, Ordering::AcqRel) {
                QUIET.store(quiet, Ordering::Release);
            }
            let quiet = quiet && still_quiet();
            let Ok(hwnd) = window.hwnd() else { return };
            if quiet {
                // SAFETY: The window is alive, and this is its own thread.
                unsafe { ShowWindow(hwnd.0, SW_SHOWNOACTIVATE) };
            }
            // This does nothing more to a window that is on the screen already.
            let _ = window.show();
            if !quiet {
                // SAFETY: As above. Windows refuses when the player is busy elsewhere.
                unsafe { SetForegroundWindow(hwnd.0) };
            }
        }
        #[cfg(not(windows))]
        {
            let _ = window.show();
            let _ = window.set_focus();
        }
    })
}

fn show_fitted(window: &tauri::WebviewWindow, min: (f64, f64)) -> tauri::Result<()> {
    let fit = || -> tauri::Result<()> {
        let Some(monitor) = window.current_monitor()?.or(window.primary_monitor()?) else {
            return Ok(());
        };
        let work = monitor.work_area();
        let outer = window.outer_size()?;
        let inner = window.inner_size()?;
        let (x, width) = fit_axis(work.position.x, work.size.width, outer.width, inner.width);
        let (y, height) = fit_axis(work.position.y, work.size.height, outer.height, inner.height);
        let scale = window.scale_factor()?;
        let minimum = tauri::LogicalSize::new(min.0, min.1).to_physical::<u32>(scale);
        window.set_min_size(Some(tauri::PhysicalSize::new(
            minimum.width.min(width),
            minimum.height.min(height),
        )))?;
        if width < inner.width || height < inner.height {
            window.set_size(tauri::PhysicalSize::new(width, height))?;
        }
        window.set_position(tauri::PhysicalPosition::new(x, y))
    };
    if fit().is_err() {
        debug("Monitor work area unavailable, using system placement");
    }
    show_new(window.as_ref().window())?;
    #[cfg(windows)]
    {
        let shown = window.clone();
        thread::spawn(move || {
            thread::sleep(Duration::from_millis(300));
            let target = shown.clone();
            let _ = shown.run_on_main_thread(move || {
                if check_placement(&target).is_err() {
                    debug("Could not verify visible window placement");
                }
            });
        });
    }
    Ok(())
}

fn resize(window: &tauri::WebviewWindow, delta: (i32, i32)) -> tauri::Result<()> {
    if window.is_maximized()? || window.is_fullscreen()? || window.is_minimized()? {
        return Ok(());
    }
    let Some(monitor) = window.current_monitor()? else {
        return Ok(());
    };
    let scale = window.scale_factor()?;
    let inner = window.inner_size()?;
    let outer = window.outer_size()?;
    let work = monitor.work_area().size;
    let available = tauri::PhysicalSize::new(
        work.width.saturating_sub(outer.width.saturating_sub(inner.width)),
        work.height.saturating_sub(outer.height.saturating_sub(inner.height)),
    );
    let current = inner.to_logical::<f64>(scale);
    let target = target_size(current, available.to_logical(scale), delta);
    if current != target {
        window.set_size(target)?;
    }
    Ok(())
}

// Keep the persistent launcher separate from the private game context.
// Leave platform defaults alone for ordinary installations.
fn webview_directory(root: Option<&Path>, role: &str) -> io::Result<Option<PathBuf>> {
    let Some(root) = root else { return Ok(None) };
    if !root.is_absolute() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "MUD_PORTABLE_DATA must be an absolute path",
        ));
    }
    let path = root.join("webview").join(role);
    std::fs::create_dir_all(&path)?;
    Ok(Some(path))
}

/// Tells whether the client opens the player's browser before the game starts.
fn browser_sign_in(args: &[OsString]) -> bool {
    args.iter().any(|arg| arg == "--passkey" || arg == "--tsunami-passkey")
}

fn run() -> io::Result<i32> {
    let mut client = background_command(client_path()?);
    let args: Vec<_> = env::args_os().skip(1).collect();
    if args.first().is_some_and(|a| a == "--native-file-dialog") {
        #[cfg(target_os = "linux")]
        if args.len() == 1 {
            return file_dialog::run();
        }
        return Err(io::ErrorKind::Unsupported.into());
    }
    if args.is_empty() || launcher::is_link(&args[0]) {
        return launcher::run(&args);
    }
    // Kept to the end, so that a later launcher sees this game.
    let _open = launcher::hold_game();
    client.args(&args);
    // Forward non-interactive CLI modes unmodified.
    if args[0] == "--inspect-module" || args[0] == "--inspect-package" || args[0] == "--help" || args[0] == "-h" {
        return Ok(client.status()?.code().unwrap_or(1));
    }
    if !args.iter().any(|arg| arg == "--web") {
        client.arg("--web");
    }
    let root = env::var_os("MUD_PORTABLE_DATA").map(PathBuf::from);
    let data = webview_directory(root.as_deref(), "game")?;
    let mut bytes = [0u8; 32];
    getrandom::fill(&mut bytes).map_err(|error| io::Error::other(error.to_string()))?;
    let key: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
    client.env("MUD_DESKTOP_RESIZE_KEY", &key);
    #[cfg(any(target_os = "linux", windows))]
    client.env("MUD_DESKTOP_DIALOG_PID", std::process::id().to_string());
    // SSH and certificate questions and passkey sign-in happen outside this
    // window, so it waits for them. Every other session shows a loading page
    // straight away.
    let has = |flag: &str| args.iter().any(|arg| arg == flag);
    let asked = has("--tls") && env::var_os("MUD_PROFILE_PIPE").is_some();
    let early = !(asked || has("--ssh") || browser_sign_in(&args));
    debug("Starting game host");
    let mut child = client.stderr(Stdio::piped()).spawn()?;
    let mut stderr = BufReader::new(child.stderr.take().unwrap());
    let session = StopOnDrop(Session::new(child));
    let game = session.0.clone();
    let closing = Arc::new(AtomicBool::new(false));
    let closed = closing.clone();
    let app = tauri::Builder::default()
        .plugin(text_menu::plugin())
        .setup(move |app| {
            let console = Arc::new(Mutex::new(None::<Url>));
            let allowed = console.clone();
            let popups = app.handle().clone();
            let page = loading_page(env::var("MIST_UI_THEME").ok().as_deref());
            let mut builder = WebviewWindowBuilder::new(app, "main", WebviewUrl::App(page.into()));
            if let Some(data) = data.clone() {
                builder = builder.data_directory(data);
            }
            let window = builder
                .visible(false)
                // Reload, print and search of the browser have no place in an app window.
                .browser_accelerator_keys(false)
                .title(title_name())
                .inner_size(1152.0, 800.0)
                .incognito(true)
                .on_navigation(move |next| may_navigate(allowed.lock().unwrap().as_ref(), next))
                .initialization_script(game_window::SCRIPT)
                .initialization_script(game_window::STAY)
                .on_page_load(|window, load| match load.event() {
                    // The page that drew them is gone.
                    PageLoadEvent::Started => own_windows::close_all(window.app_handle(), "main"),
                    PageLoadEvent::Finished => {
                        game_window::tell(window.as_ref(), KEPT_ON_TOP.load(Ordering::Acquire), "", 0, None);
                    }
                })
                .on_new_window(move |url, features| {
                    if let Some(answer) = own_windows::open(&popups, "main", &url, features, data.clone()) {
                        return answer;
                    }
                    match url.as_str() {
                        game_window::ON_TOP | game_window::NOT_ON_TOP => {
                            let handle = popups.clone();
                            let on = url.as_str() == game_window::ON_TOP;
                            tauri::async_runtime::spawn_blocking(move || keep_on_top(&handle, on));
                        }
                        _ => {
                            font_links::open(&url);
                        }
                    }
                    NewWindowResponse::Deny
                })
                .build();
            let Ok(window) = window else {
                report_error("Could not open the console window.");
                app.handle().exit(1);
                return Ok(());
            };
            #[cfg(target_os = "linux")]
            own_windows::allow(window.as_ref())?;
            // The program ends with its last window.
            let main = app.handle().clone();
            window.on_window_event(move |event| match event {
                tauri::WindowEvent::Destroyed => own_windows::close_all(&main, "main"),
                tauri::WindowEvent::CloseRequested { api, .. } if UNSAVED.load(Ordering::Acquire) => {
                    api.prevent_close();
                    if let Some(window) = main.get_webview_window("main") {
                        ask_to_close(window);
                    }
                }
                _ => {}
            });
            if early {
                show_fitted(&window, (360., 420.))?;
                debug("Loading window opened");
            }
            let handle = app.handle().clone();
            thread::spawn(move || {
                let mut shown = early;
                let started = start_url(&mut stderr, &key, || {
                    if !shown && !closed.load(Ordering::Acquire) {
                        shown = show_later(&window);
                        debug("Loading window opened");
                    }
                });
                // Closing the window also ends the client's output. That is
                // not a startup failure.
                if closed.load(Ordering::Acquire) {
                    return;
                }
                let failure = match started {
                    Ok(Some(url)) => {
                        debug("Game host ready");
                        let token = url.fragment().unwrap_or_default().to_owned();
                        *console.lock().unwrap() = Some(url.clone());
                        let _ = game.console.set(url.clone());
                        if window.navigate(url).is_ok() && (shown || show_later(&window)) {
                            debug("Console window opened");
                            let code = watch(window, &game.child, stderr, key, token);
                            if code != 0 && !closed.load(Ordering::Acquire) {
                                report_stopped();
                            }
                            return handle.exit(code);
                        }
                        Some("Could not open the console window.".into())
                    }
                    Ok(None) => None,
                    Err(error) => Some(error.to_string()),
                };
                let _ = window.hide();
                let code = if let Some(message) = failure {
                    report_error(&message);
                    1
                } else {
                    let code = exit_code(&game.child);
                    #[cfg(windows)]
                    if code != 0 && !closed.load(Ordering::Acquire) {
                        if browser_sign_in(&args) {
                            report_error("Browser sign-in did not finish. Choose Connect to try again, or choose another way to sign in.");
                        } else {
                            report_error("The game client stopped before opening the console. Check your connection, files and profile settings. Use mist-client.exe from a terminal for details.");
                        }
                    }
                    code
                };
                handle.exit(code);
            });
            Ok(())
        })
        .build(tauri::generate_context!())
        .map_err(|_| io::Error::other("failed to initialize Tauri"))?;
    Ok(app.run_return(move |_, event| {
        if let tauri::RunEvent::Exit = event {
            closing.store(true, Ordering::Release);
            session.0.stop();
            debug("Game host stopped");
        }
    }))
}

// The window still shows the last game text behind this message.
fn report_stopped() {
    report_error("The game client stopped unexpectedly. Choose Connect to open the profile again.");
}

fn loading_page(theme: Option<&str>) -> &'static str {
    match theme {
        Some("light") => "loading.html#light",
        Some("dark") => "loading.html#dark",
        _ => "loading.html",
    }
}

// Only the local loading page may open before the console. After that, only
// the console with its key may: going back must not leave a running game. The
// page drops the key from its address, so a browser refresh would lose the game.
// Its own reload puts the key back first.
fn may_navigate(console: Option<&Url>, next: &Url) -> bool {
    match console {
        Some(console) => next == console,
        None => {
            next.path() == "/loading.html"
                && matches!(
                    (next.scheme(), next.host_str()),
                    ("tauri", Some("localhost")) | ("http" | "https", Some("tauri.localhost"))
                )
        }
    }
}

/// Whether the page has words that only it knows.
static UNSAVED: AtomicBool = AtomicBool::new(false);

/// Closes the window of a single game if the player agrees to lose the changes.
fn ask_to_close(window: tauri::WebviewWindow) {
    const QUESTION: &str = "Changes in Files are not saved. Close the game and lose them?";
    static ASKING: AtomicBool = AtomicBool::new(false);
    if ASKING.swap(true, Ordering::AcqRel) {
        return;
    }
    let answer = |window: &tauri::WebviewWindow, yes: bool| {
        ASKING.store(false, Ordering::Release);
        if yes {
            let _ = window.destroy();
        }
    };
    #[cfg(windows)]
    {
        use windows::{
            core::{w, HSTRING},
            Win32::UI::WindowsAndMessaging::{MessageBoxW, IDYES, MB_DEFBUTTON2, MB_ICONWARNING, MB_YESNO},
        };
        let owner = window.hwnd().ok().map(|hwnd| hwnd.0 as usize);
        // The window goes on drawing meanwhile.
        thread::spawn(move || {
            let owner = owner.map(|hwnd| windows::Win32::Foundation::HWND(hwnd as *mut _));
            let style = MB_YESNO | MB_ICONWARNING | MB_DEFBUTTON2;
            // SAFETY: The text outlives the call, and Windows checks the owner.
            let choice = unsafe { MessageBoxW(owner, &HSTRING::from(QUESTION), w!("M*st"), style) };
            answer(&window, choice == IDYES);
        });
    }
    #[cfg(target_os = "linux")]
    {
        use gtk::prelude::*;
        let parent = window.gtk_window().ok();
        let dialog = gtk::MessageDialog::new(
            parent.as_ref(),
            gtk::DialogFlags::MODAL,
            gtk::MessageType::Warning,
            gtk::ButtonsType::YesNo,
            QUESTION,
        );
        dialog.set_default_response(gtk::ResponseType::No);
        dialog.connect_response(move |dialog, response| {
            dialog.close();
            answer(&window, response == gtk::ResponseType::Yes);
        });
        dialog.show();
    }
    #[cfg(not(any(windows, target_os = "linux")))]
    answer(&window, true);
}

/// Whether the player keeps this single-game window above other programs. Not remembered.
static KEPT_ON_TOP: AtomicBool = AtomicBool::new(false);

fn keep_on_top(app: &AppHandle, on: bool) {
    let Some(window) = app.get_webview_window("main") else {
        return;
    };
    if window.set_always_on_top(on).is_ok() {
        KEPT_ON_TOP.store(on, Ordering::Release);
    }
    game_window::tell(window.as_ref(), KEPT_ON_TOP.load(Ordering::Acquire), "", 0, None);
}

fn show_later(window: &tauri::WebviewWindow) -> bool {
    let shown = window.clone();
    window
        .run_on_main_thread(move || {
            if show_fitted(&shown, (360., 420.)).is_err() {
                report_error("Could not open the console window.");
                shown.app_handle().exit(1);
            }
        })
        .is_ok()
}

// Never hold the lock while waiting: closing the window needs it to stop the
// client.
fn exit_code(child: &Mutex<Child>) -> i32 {
    loop {
        let result = child.lock().unwrap().try_wait();
        match result {
            Ok(None) => thread::sleep(Duration::from_millis(200)),
            Ok(Some(status)) => return status.code().unwrap_or(1),
            Err(_) => return 1,
        }
    }
}

// Follow private requests from the client until it exits with this code.
fn watch(
    window: tauri::WebviewWindow,
    child: &Mutex<Child>,
    stderr: impl BufRead + Send + 'static,
    key: String,
    token: String,
) -> i32 {
    let pending = Arc::new(Mutex::new(None));
    let requests = pending.clone();
    let focus = Arc::new(AtomicBool::new(false));
    let focus_request = focus.clone();
    let (wake, woken) = sync_channel(1);
    thread::spawn(move || {
        for bytes in stderr.split(b'\n').map_while(Result::ok) {
            let text = String::from_utf8_lossy(&bytes);
            let line = text.trim_end_matches('\r');
            if let Some(id) = line.strip_prefix("MudFocus: ") {
                if id == key {
                    focus_request.store(true, Ordering::Release);
                    let _ = wake.try_send(());
                }
            } else if line.starts_with("MudWindow:") {
                if let Some(delta) = resize_delta(line, &key) {
                    *requests.lock().unwrap() = Some(delta);
                    let _ = wake.try_send(());
                }
            } else if let Some(unsaved) = line.strip_prefix("MudUnsaved: ") {
                if let Some((id, flag)) = unsaved.split_once(' ') {
                    if id == key {
                        UNSAVED.store(flag == "1", Ordering::Release);
                    }
                }
            } else if !line.contains(&key) && !line.contains(&token) {
                diagnostic(&mut io::stderr(), line);
            }
        }
    });
    loop {
        if focus.swap(false, Ordering::AcqRel) {
            let _ = window.unminimize();
            let _ = window.set_focus();
        }
        let delta = pending.lock().unwrap().take();
        if let Some(delta) = delta {
            if resize(&window, delta).is_err() {
                diagnostic(&mut io::stderr(), "mist-desktop: window resize unavailable");
            }
        }
        let result = child.lock().unwrap().try_wait();
        match result {
            Ok(None) => {
                // The end of its output tells that the client is gone. Looking is only for a client
                // whose output a descendant keeps open, so it can be rare.
                if woken.recv_timeout(Duration::from_secs(1)) != Err(RecvTimeoutError::Timeout) {
                    // Bound the rate even if a script repeatedly requests sizes.
                    thread::sleep(Duration::from_millis(200));
                }
            }
            Ok(Some(status)) => return status.code().unwrap_or(1),
            Err(_) => return 1,
        }
    }
}

fn main() {
    let code = run().unwrap_or_else(|error| {
        report_error(&error.to_string());
        1
    });
    std::process::exit(code);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(windows)]
    #[test]
    fn a_quiet_start_is_known_by_what_the_starter_asked() {
        let asked = |flags, show| {
            starts_quietly(&windows_sys::Win32::System::Threading::STARTUPINFOW {
                dwFlags: flags,
                wShowWindow: show,
                ..Default::default()
            })
        };
        assert!([2, 4, 6, 7, 8].into_iter().all(|show| asked(1, show)));
        assert!([1, 3, 5, 10].into_iter().all(|show| !asked(1, show)));
        assert!(!asked(0, 4), "the number only counts with its flag");
    }

    #[test]
    fn both_passkey_flags_sign_in_through_the_browser() {
        let found = |args: &[&str]| browser_sign_in(&args.iter().map(OsString::from).collect::<Vec<_>>());
        assert!(found(&[
            "game.example",
            "4000",
            "--tls",
            "--passkey",
            "https://play.example/"
        ]));
        assert!(found(&["game.example", "4000", "--tls", "--tsunami-passkey"]));
        assert!(!found(&["game.example", "4000", "--tls", "--saved-login"]));
    }

    #[cfg(windows)]
    #[test]
    fn hidden_children_retain_redirected_pipes() {
        use std::io::Write;
        let mut child = background_command(env::var_os("ComSpec").unwrap())
            .args(["/d", "/q", "/c", "set /p reply=& set reply"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        child.stdin.take().unwrap().write_all(b"relay-ok\r\n").unwrap();
        let output = child.wait_with_output().unwrap();
        assert!(output.status.success());
        assert!(String::from_utf8_lossy(&output.stdout).contains("reply=relay-ok"));
    }

    #[cfg(unix)]
    #[test]
    fn dropping_a_session_stops_and_reaps_the_child() {
        let child = Command::new("sleep").arg("30").spawn().unwrap();
        let session = StopOnDrop(Session::new(child));
        let observer = session.0.child.clone();
        assert!(observer.lock().unwrap().try_wait().unwrap().is_none());
        drop(session);
        assert!(observer.lock().unwrap().try_wait().unwrap().is_some());
    }

    #[test]
    fn portable_webviews_use_separate_directories() {
        assert!(webview_directory(None, "game").unwrap().is_none());
        assert!(webview_directory(Some(Path::new("relative")), "game").is_err());
        let root = tempfile::tempdir().unwrap();
        for role in ["launcher", "game"] {
            let path = webview_directory(Some(root.path()), role).unwrap().unwrap();
            assert_eq!(path, root.path().join("webview").join(role));
            assert!(path.is_dir());
        }
    }

    #[test]
    fn first_launch_fits_scaled_frame_and_offset_work_area() {
        assert_eq!(fit_axis(-1920, 1920, 1752, 1728), (-1836, 1728));
        assert_eq!(fit_axis(48, 1032, 1258, 1200), (48, 974));
        assert_eq!(fit_axis(0, 728, 749, 710), (0, 689));
        assert_eq!(fit_axis(0, 1040, 839, 800), (100, 800));
    }

    #[test]
    fn visible_window_keeps_its_position_unless_clipped() {
        assert_eq!(visible_axis(-260, 579, 0, 728), (0, 728));
        assert_eq!(visible_axis(-130, 570, 48, 1080), (48, 700));
        assert_eq!(visible_axis(380, 1180, 0, 1040), (240, 800));
        assert_eq!(visible_axis(-1750, -450, -1920, 0), (-1750, 1300));
        assert_eq!(visible_axis(-2060, -100, -1920, 0), (-1920, 1920));
        assert_eq!(visible_axis(240, 1040, 0, 1040), (240, 800));
    }

    #[cfg(windows)]
    #[test]
    #[ignore = "requires a single 1024x600 virtual display"]
    fn clipped_native_frame_is_recovered() -> windows::core::Result<()> {
        use windows::{
            core::w,
            Win32::{
                Foundation::RECT,
                UI::WindowsAndMessaging::{
                    CreateWindowExW, DestroyWindow, GetWindowRect, WS_EX_NOACTIVATE, WS_OVERLAPPEDWINDOW, WS_VISIBLE,
                },
            },
        };
        let mut before = RECT::default();
        let mut after = RECT::default();
        // SAFETY: Use the built-in STATIC class on this thread and release
        // the test window before asserting its recorded bounds.
        unsafe {
            let hwnd = CreateWindowExW(
                WS_EX_NOACTIVATE,
                w!("STATIC"),
                w!("Placement test"),
                WS_OVERLAPPEDWINDOW | WS_VISIBLE,
                28,
                -260,
                1168,
                839,
                None,
                None,
                None,
                None,
            )?;
            GetWindowRect(hwnd, &mut before)?;
            let result = fit_native_frame(hwnd);
            GetWindowRect(hwnd, &mut after)?;
            DestroyWindow(hwnd)?;
            result?;
        }
        assert!(before.top < 0);
        assert!(after.top >= 0 && after.left >= 0 && after.bottom <= 600 && after.right <= 1024);
        assert!(after.bottom - after.top >= 420 && after.right - after.left >= 360);
        Ok(())
    }

    #[test]
    fn native_requests_are_private_and_bounded() {
        assert_eq!(resize_delta("MudWindow: key 100 -32", "key"), Some((100, -32)));
        for bad in [
            "MudWindow: other 4 5",
            "MudWindow: key -65536 6",
            "MudWindow: key 8 9 1",
            "Lua: MudWindow: key 2 4",
        ] {
            assert_eq!(resize_delta(bad, "key"), None);
        }
        let current = tauri::LogicalSize::new(800., 600.);
        let work = tauri::LogicalSize::new(1920., 1080.);
        assert_eq!(
            target_size(current, work, (100, -32)),
            tauri::LogicalSize::new(900., 568.)
        );
        assert_eq!(
            target_size(current, work, (-1000, 2000)),
            tauri::LogicalSize::new(360., 1080.)
        );
    }

    #[test]
    fn debug_output_hides_control_frames_before_and_after_startup() {
        let secret = "cd".repeat(32);
        let url = format!("http://127.0.0.1:5432/#{secret}");
        let records = format!("Starting\r\nMudWindow: {secret} 1 2\nMudFocus: {secret}\nMudReady: {}\nMudReady: {secret}\nConsole: {url}\r\n", "ab".repeat(32));
        let mut out = Vec::new();
        let mut ready = 0;
        assert_eq!(
            read_startup(&mut records.as_bytes(), &mut out, &secret, || ready += 1)
                .unwrap()
                .unwrap()
                .as_str(),
            url
        );
        for line in [
            format!("Console: {url}"),
            format!("Lua: {url}"),
            format!("MudWindow:{secret}"),
            format!("MudFocus: {secret}"),
            format!("MudReady: {secret}"),
        ] {
            diagnostic(&mut out, &line);
        }
        assert_eq!(ready, 1, "only this session's key counts");
        diagnostic(&mut out, "Lua: sample failure");
        assert_eq!(out, b"Starting\nLua: sample failure\n");
        let mut broken = io::Cursor::new(&mut [] as &mut [u8]);
        assert!(read_startup(&mut records.as_bytes(), &mut broken, &secret, || {})
            .unwrap()
            .is_some());
    }

    #[test]
    fn navigation_follows_the_startup_stage() {
        let url = |s: &str| Url::parse(s).unwrap();
        let console = url("http://127.0.0.1:3456/#token");
        let loading = [
            "tauri://localhost/loading.html#dark",
            "http://tauri.localhost/loading.html",
        ];
        for page in loading {
            assert!(may_navigate(None, &url(page)));
            assert!(!may_navigate(Some(&console), &url(page)));
        }
        for page in [
            "http://127.0.0.1:3456/",
            "tauri://localhost/index.html",
            "http://localhost/loading.html",
            "https://example.com/loading.html",
        ] {
            assert!(!may_navigate(None, &url(page)));
        }
        assert!(may_navigate(Some(&console), &console));
        for page in [
            "http://127.0.0.1:3456/",
            "http://127.0.0.1:3456/#other",
            "http://127.0.0.1:3457/#token",
            "http://127.0.0.1:3456/other#token",
            "https://example.com/",
        ] {
            assert!(!may_navigate(Some(&console), &url(page)));
        }
        assert_eq!(loading_page(Some("light")), "loading.html#light");
        assert_eq!(loading_page(Some("other")), "loading.html");
    }

    #[test]
    fn accepts_only_the_local_console_protocol() {
        let token = "cd".repeat(32);
        let mut stderr = io::Cursor::new(format!("diagnostic\nConsole: http://127.0.0.1:3456/#{token}\nmore\n"));
        let url = start_url(&mut stderr, &token, || {}).unwrap().unwrap();
        assert_eq!(url.port(), Some(3456));
        assert_eq!(url.fragment(), Some(token.as_str()));
        assert_eq!(stderr.lines().next().unwrap().unwrap(), "more");
        for bad in [
            "localhost:3456",
            "127.0.0.1:0",
            "127.0.0.1:1@evil.test:80",
            "127.0.0.1:7/foo",
            "127.0.0.1:7/..",
        ] {
            let mut stderr = io::Cursor::new(format!("Console: http://{bad}/#{token}\n"));
            let error = start_url(&mut stderr, &token, || {}).unwrap_err();
            assert!(!error.to_string().contains(&token));
        }
        assert!(console_url("Console: http://127.0.0.1:7/#abc").is_none());
        assert!(start_url(&mut io::empty(), &token, || {}).unwrap().is_none());
    }
}
