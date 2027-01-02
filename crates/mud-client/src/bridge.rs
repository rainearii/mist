//! Serve the bundled console on a fresh loopback port for one session.
//! The URL fragment never travels to the server. JS uses it as a bearer token.
mod explore;
mod fonts;
mod packages;
use crate::art::Art;
pub(crate) use packages::Reply as PackageReply;
use std::{
    collections::VecDeque,
    io,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex,
    },
};

use crate::theme::Theme;
use axum::{
    extract::{DefaultBodyLimit, Query, Request, State},
    http::{header, HeaderMap, HeaderValue, StatusCode},
    middleware::{self, Next},
    response::{IntoResponse, Response},
    routing::{get, post},
    Json, Router,
};
use mud_lua::interrupt::Interrupt;
use serde::Deserialize;
use tokio::sync::{mpsc, watch};

type Movies = Arc<Mutex<std::collections::BTreeMap<u64, Arc<[u8]>>>>;
async fn movie(State(console): State<Arc<Console>>, Query(query): Query<AudioQuery>) -> Response {
    match console.movies.lock().unwrap().get(&query.id).cloned() {
        Some(bytes) => axum::body::Bytes::from_owner(bytes).into_response(),
        None => StatusCode::NOT_FOUND.into_response(),
    }
}
type Audio = Arc<Mutex<std::collections::BTreeMap<u64, mud_lua::automation::media::Clip>>>;
#[derive(Deserialize)]
struct AudioQuery {
    id: u64,
}
async fn audio(State(console): State<Arc<Console>>, Query(query): Query<AudioQuery>) -> Response {
    let clip = console.audio.lock().unwrap().get(&query.id).cloned();
    match clip {
        Some(clip) => (
            [(header::CONTENT_TYPE, clip.mime)],
            axum::body::Bytes::from_owner(clip.bytes),
        )
            .into_response(),
        None => StatusCode::NOT_FOUND.into_response(),
    }
}
type Artwork = Arc<Mutex<Arc<Art>>>;
/// The session thread's side of the console server: state to publish, input to receive.
pub struct Bridge {
    launch: LaunchSlot,
    pub art: Artwork,
    pub generation: u64,
    pub movies: Movies,
    pub audio: Audio,
    pub images: crate::map_images::Images,
    pub state: watch::Sender<String>,
    pub input: mpsc::Receiver<Command>,
    /// What the player typed while the profile reloaded. It comes before `input`.
    held: VecDeque<Command>,
}

impl Bridge {
    pub async fn recv(&mut self) -> Option<Command> {
        match self.held.pop_front() {
            Some(command) => Some(command),
            None => self.input.recv().await,
        }
    }

    /// Drops what waits for the previous Lua state, such as clicks on its widgets, and keeps
    /// typed commands. True if the player closed the game.
    pub fn after_reload(&mut self) -> bool {
        while let Ok(command) = self.input.try_recv() {
            match command {
                Command::Quit => return true,
                Command::Send { .. } => self.held.push_back(command),
                _ => {}
            }
        }
        false
    }
}

#[derive(Deserialize, serde::Serialize, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum PointerKind {
    Press,
    Double,
    Release,
    Move,
    Enter,
    Leave,
    Wheel,
}

impl PointerKind {
    pub const ALL: [Self; 7] = [
        Self::Press,
        Self::Double,
        Self::Release,
        Self::Move,
        Self::Enter,
        Self::Leave,
        Self::Wheel,
    ];

    pub fn setter(self) -> &'static str {
        match self {
            Self::Press => "setLabelClickCallback",
            Self::Double => "setLabelDoubleClickCallback",
            Self::Release => "setLabelReleaseCallback",
            Self::Move => "setLabelMoveCallback",
            Self::Enter => "setLabelOnEnter",
            Self::Leave => "setLabelOnLeave",
            Self::Wheel => "setLabelWheelCallback",
        }
    }

    pub fn activates(self) -> bool {
        matches!(self, Self::Press | Self::Double | Self::Release)
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Pointer {
    pub kind: PointerKind,
    #[serde(default)]
    pub drag: u32,
    pub button: u8,
    pub buttons: u8,
    pub gx: i32,
    pub gy: i32,
    /// Position over the profile's surface, absent for keyboard activation.
    #[serde(default)]
    pub at: Option<(i32, i32)>,
    pub dx: i16,
    pub dy: i16,
}

impl Pointer {
    fn valid(&self) -> bool {
        self.button <= 2
            && self.buttons <= 7
            && (self.kind.activates() || self.button == 0)
            && (self.kind == PointerKind::Wheel || (self.dx == 0 && self.dy == 0))
    }
}

impl Default for Pointer {
    fn default() -> Self {
        Self {
            kind: PointerKind::Press,
            drag: 0,
            button: 0,
            buttons: 1,
            gx: 0,
            gy: 0,
            at: None,
            dx: 0,
            dy: 0,
        }
    }
}

/// Everything a page can ask of the session thread.
#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "lowercase", deny_unknown_fields)]
pub enum Command {
    ShareText {
        revision: u64,
        text: String,
    },
    DismissLink {
        id: u64,
    },
    /// The browser version's login form.
    Login {
        name: String,
        password: String,
    },
    GameLink {
        id: u64,
        accept: bool,
    },
    PackageOffer {
        id: u64,
        answer: crate::offers::Answer,
    },
    MapOffer {
        id: u64,
        answer: crate::offers::maps::Answer,
    },
    /// "Download map from the game". It only opens the question.
    MapDownload,
    /// The answer to the note that Discord shows M*st.
    DiscordNote {
        keep: bool,
    },
    /// The user opened a spoiler or used an OSC 8 link.
    LinkClick {
        id: u32,
    },
    Focus {
        focused: bool,
    },
    Voices {
        names: Vec<String>,
    },
    Media {
        id: u64,
        status: String,
    },
    Speech {
        id: u64,
        status: String,
    },
    Button {
        id: i32,
    },
    Activate {
        id: i32,
    },
    Key {
        id: i32,
        code: i32,
        modifiers: i32,
        #[serde(skip)]
        reply: Option<tokio::sync::oneshot::Sender<Option<String>>>,
    },
    /// No game text or command history, even if the client already reconnected.
    StartupReconnect,
    /// Give up a connection that is being retried. Nothing else is ended.
    StopRetry,
    Send {
        text: String,
        secret: bool,
        #[serde(default)]
        entry: bool,
    },
    MousePosition {
        x: u16,
        y: u16,
    },
    Resize {
        cols: u16,
        rows: u16,
        width: u16,
        height: u16,
        #[serde(default)]
        device: mud_lua::console::Device,
    },
    #[serde(rename = "widgetcommand")]
    SubmitField {
        name: String,
        text: String,
    },
    MouseMenu {
        name: String,
        id: u64,
        selection: Option<[(usize, usize, u64); 2]>,
    },
    #[serde(rename = "commandmenu")]
    FieldMenu {
        name: String,
        id: u64,
    },
    LabelLink {
        name: String,
        target: String,
    },
    EditText {
        name: String,
        revision: u64,
        writer: u32,
        text: String,
    },
    AreaGraph {
        area: Option<i32>,
        page: u32,
    },
    Search {
        query: String,
    },
    Preview {
        from: i32,
        to: i32,
        /// Start the planned route at once instead of waiting for a review.
        #[serde(default)]
        walk: bool,
    },
    MapTool {
        request: Box<crate::map_tools::Request>,
    },
    MapPoint {
        generation: u32,
        from: i32,
        position: Option<[f64; 2]>,
        toggle: Option<i32>,
        #[serde(default)]
        clear: bool,
    },
    /// A mouse button went down on any view of the map.
    MapPress {
        #[serde(default)]
        click: Option<mud_lua::mapper::MapClick>,
    },
    MapHover {
        room: Option<i32>,
        view: mud_lua::mapper::MapSurface,
    },
    RevealWindow {
        profile: u64,
        name: String,
    },
    /// The player moved a window or map view to its own desktop window, or back.
    OwnWindow {
        profile: u64,
        name: Option<String>,
        view: Option<i32>,
        place: Option<mud_lua::geyser::own_windows::Place>,
        /// With no place: it is only back because the page was reloaded.
        #[serde(default)]
        keep: bool,
    },
    /// The player dragged the divider of a dock. An edge left out is automatic.
    DockSizes {
        profile: u64,
        sizes: mud_lua::geyser::own_windows::DockSizes,
    },
    Window {
        name: String,
        dock: String,
        position: (i32, i32),
        size: (i32, i32),
    },
    ViewCamera {
        profile: u64,
        generation: u32,
        view: i32,
        action: crate::roomview::CameraAction,
    },
    Zoom {
        area: i32,
        percent: u16,
    },
    Walk {
        id: u32,
    },
    CancelWalk,
    PauseAutomation {
        generation: u64,
        paused: bool,
    },
    /// Never queued: the session is stuck in the call it names.
    StopScript {
        call: u64,
    },
    /// Never queued: ends the process if the session is still in this call,
    /// which was asked to stop and did not.
    EndMist {
        call: u64,
    },
    /// Turns on again what was switched off with that call.
    SwitchOn {
        call: u64,
    },
    #[serde(skip)]
    McpSettings {
        request: McpRequest,
        reply: tokio::sync::oneshot::Sender<Result<serde_json::Value, &'static str>>,
    },
    #[serde(skip)]
    Packages {
        generation: u64,
        request: crate::package_manager::Request,
        reply: PackageReply,
    },
    #[serde(skip)]
    Automation {
        request: crate::edit_automation::Request,
        reply: tokio::sync::oneshot::Sender<Result<crate::edit_automation::View, String>>,
    },
    #[serde(skip)]
    Display {
        request: crate::display::Preference,
        reply: tokio::sync::oneshot::Sender<bool>,
    },
    #[serde(skip)]
    Atlas {
        request: Box<crate::atlas::Request>,
        reply: tokio::sync::oneshot::Sender<Option<crate::atlas::Survey>>,
    },
    #[serde(skip)]
    MapGames {
        request: crate::map_games::Request,
        reply: tokio::sync::oneshot::Sender<Result<crate::map_games::Reply, &'static str>>,
    },
    #[serde(skip)]
    Variables {
        request: crate::variables::Request,
        reply: tokio::sync::oneshot::Sender<Result<crate::variables::Reply, &'static str>>,
    },
    #[serde(skip)]
    Notepad {
        request: crate::notepad::Request,
        reply: tokio::sync::oneshot::Sender<Result<serde_json::Value, String>>,
    },
    #[serde(skip)]
    MapCopy {
        request: crate::map_copy::Request,
        reply: tokio::sync::oneshot::Sender<Result<String, &'static str>>,
    },
    #[serde(skip)]
    ForgetHistory {
        request: ForgetHistory,
        reply: tokio::sync::oneshot::Sender<bool>,
    },
    #[serde(skip)]
    Scrollback {
        request: ScrollRequest,
        reply: tokio::sync::oneshot::Sender<Vec<String>>,
    },
    Page {
        revision: u64,
        to: crate::screen::PageTo,
    },
    Latest {
        revision: u64,
        /// A mini console. None is the main console.
        name: Option<String>,
    },
    Step {
        from: i32,
        to: i32,
        direction: String,
    },
    Link {
        id: String,
        choice: usize,
    },
    Click {
        #[serde(default)]
        event: Pointer,
        name: String,
        x: i32,
        y: i32,
    },
    Transcript {
        generation: u64,
        revision: u64,
        start: bool,
        html: bool,
        timestamps: bool,
    },
    Record {
        generation: u64,
        revision: u64,
        start: bool,
    },
    Replay {
        generation: u64,
        action: String,
        speed: Option<f64>,
        target: Option<u64>,
    },
    Quit,
}

struct Console {
    launch: LaunchSlot,
    movies: Movies,
    audio: Audio,
    images: crate::map_images::Images,
    art: Artwork,
    reads: tokio::sync::Semaphore,
    font_home: std::path::PathBuf,
    font_slot: tokio::sync::Semaphore,
    package_slot: tokio::sync::Semaphore,
    explore: tokio::sync::Mutex<explore::Saved>,
    host: String,
    origin: String,
    authorization: String,
    /// Quit was asked for and will be seen through.
    quitting: AtomicBool,
    theme: Arc<SharedTheme>,
    public_assets: Vec<&'static str>,
    state: Mutex<(watch::Receiver<String>, u64)>,
    /// Places for pages that rest.
    resting: tokio::sync::Semaphore,
    input: mpsc::Sender<Command>,
    interrupt: Interrupt,
}

/// The theme file that the connection manager gave this game, if it started it.
struct SharedTheme {
    path: Option<std::path::PathBuf>,
    /// The last choice read, and when.
    seen: Mutex<Option<(std::time::Instant, Theme)>>,
}

impl SharedTheme {
    fn new(path: Option<std::path::PathBuf>) -> Self {
        Self {
            path,
            seen: Mutex::new(None),
        }
    }

    /// The page asks many times a second, the file only answers a few times.
    /// A file that cannot be read keeps the last choice.
    fn read(&self) -> Option<Theme> {
        let path = self.path.as_ref()?;
        let mut seen = self.seen.lock().unwrap();
        if seen.is_none_or(|(at, _)| at.elapsed() >= std::time::Duration::from_millis(300)) {
            let theme = crate::theme::read(path).ok().or(seen.map(|(_, theme)| theme));
            *seen = theme.map(|theme| (std::time::Instant::now(), theme));
        }
        seen.map(|(_, theme)| theme)
    }

    fn write(&self, theme: Theme) -> io::Result<()> {
        let path = self.path.as_ref().ok_or(io::ErrorKind::NotFound)?;
        let mut seen = self.seen.lock().unwrap();
        crate::theme::write(path, theme)?;
        *seen = Some((std::time::Instant::now(), theme));
        Ok(())
    }
}

async fn shared_theme(shared: &Arc<SharedTheme>) -> Option<Theme> {
    let shared = shared.clone();
    crate::blocking(move || shared.read()).await.ok().flatten()
}

/// The mode to paint with before the page can ask for the game's state.
async fn theme_script(State(console): State<Arc<Console>>) -> Response {
    let shared = shared_theme(&console.theme).await;
    let mode = shared.map_or_else(
        || match std::env::var("MIST_UI_THEME").as_deref() {
            Ok("light") => "light",
            Ok("dark") => "dark",
            _ => "auto",
        },
        Theme::name,
    );
    let script = format!(
        "const launchTheme = '{mode}', themeIsShared = {};{}",
        shared.is_some(),
        include_str!("../../../ui/dist/theme.js")
    );
    ([(header::CONTENT_TYPE, "text/javascript; charset=utf-8")], script).into_response()
}

async fn set_theme(State(console): State<Arc<Console>>, Json(theme): Json<Theme>) -> StatusCode {
    if console.theme.path.is_none() {
        return StatusCode::NOT_FOUND;
    }
    let shared = console.theme.clone();
    match crate::blocking(move || shared.write(theme)).await {
        Ok(Ok(())) => StatusCode::NO_CONTENT,
        _ => StatusCode::CONFLICT,
    }
}

async fn guard(State(console): State<Arc<Console>>, req: Request, next: Next) -> Response {
    use axum::http::Method;
    use subtle::ConstantTimeEq;
    let path = req.uri().path();
    let image = matches!(path, "/art" | "/map-image" | "/audio" | "/movie");
    // New routes require the bearer by default. Only bundled files and the
    // one-use launcher can be fetched before the console learns the bearer.
    // HEAD reaches redeem_launch, which rejects it without spending the code.
    let public = matches!(*req.method(), Method::GET | Method::HEAD)
        && (console.public_assets.contains(&path)
            || path
                .strip_prefix("/launch/")
                .is_some_and(|code| code.len() == 64 && code.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))));
    let headers = req.headers();
    let single = |name, expected: &str| {
        let mut values = headers.get_all(name).iter();
        values.next().is_some_and(|value| value == expected) && values.next().is_none()
    };
    let authorized = || {
        let mut values = headers.get_all(header::AUTHORIZATION).iter();
        values
            .next()
            .is_some_and(|value| bool::from(value.as_bytes().ct_eq(console.authorization.as_bytes())))
            && values.next().is_none()
    };
    let mut response = if !single(header::HOST, &console.host)
        || (headers.contains_key(header::ORIGIN) && !single(header::ORIGIN, &console.origin))
    {
        StatusCode::FORBIDDEN.into_response()
    } else if !public && !authorized() {
        StatusCode::UNAUTHORIZED.into_response()
    } else {
        next.run(req).await
    };
    let headers = response.headers_mut();
    headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    headers.insert(header::REFERRER_POLICY, HeaderValue::from_static("no-referrer"));
    headers.insert(header::X_CONTENT_TYPE_OPTIONS, HeaderValue::from_static("nosniff"));
    headers.insert(header::CONTENT_SECURITY_POLICY, HeaderValue::from_static(if image {
        "sandbox; default-src 'none'; base-uri 'none'; form-action 'none'; frame-ancestors 'none'"
    } else {
        "default-src 'none'; script-src 'self'; style-src 'self'; connect-src 'self'; img-src 'self' data: blob:; media-src blob:; base-uri 'none'; form-action 'none'; frame-ancestors 'none'"
    }));
    response
}

// Tag the exact version we read. Polling an unchanged session avoids copying
// the scrollback and sending it to every attached renderer.
async fn snapshot(State(console): State<Arc<Console>>, headers: HeaderMap) -> Response {
    news(&console, &headers).await;
    let mut response = tagged_state(&console, &headers);
    if console.interrupt.busy_for() >= BUSY {
        // The state itself cannot say so: the busy session publishes none.
        response.headers_mut().insert(
            "x-scripts-busy",
            crate::stuck::header(console.interrupt.running().as_ref(), console.interrupt.unstoppable()),
        );
    }
    // Outside the state, so that a change reaches games that are standing still.
    if let Some(theme) = shared_theme(&console.theme).await {
        response
            .headers_mut()
            .insert("x-theme", HeaderValue::from_static(theme.name()));
    }
    response
}

/// How long scripts may hold up the session before the page offers a stop.
pub(crate) const BUSY: std::time::Duration = std::time::Duration::from_secs(3);

/// How often to look for what is not in the state: the theme and a busy script.
/// A page that has the newest state and does not rest is answered this late.
const HOLD: std::time::Duration = std::time::Duration::from_millis(300);

/// How long a resting page waits when there is no news at all. Each answer costs
/// its browser part work. The page gives up on a client after 6 seconds.
const REST: std::time::Duration = std::time::Duration::from_secs(4);

/// How often to look while a page rests. Every look wakes this process and reads a file.
const LOOK: std::time::Duration = std::time::Duration::from_secs(1);

/// A browser opens 6 connections to one address for all its pages. If resting pages held them all,
/// a command would wait for one of them. More pages than this are answered after [`HOLD`].
const RESTING: usize = 3;

/// A page that rests says so with the theme it shows, or with nothing for none.
const RESTS: &str = "x-rest";

/// Return once there is something that the page does not have, or after a while.
async fn news(console: &Console, headers: &HeaderMap) {
    let rx = {
        let state = console.state.lock().unwrap();
        let (rx, version) = &*state;
        let tag = format!(r#""{version}""#);
        if headers.get(header::IF_NONE_MATCH).is_none_or(|v| v != &tag) {
            return;
        }
        rx.clone()
    };
    let rests = headers.get(RESTS);
    // Kept until this page is answered or gone.
    let place = rests.and_then(|_| console.resting.try_acquire().ok());
    let rests = rests.filter(|_| place.is_some());
    next_news(rx, rests, &console.interrupt, &console.theme).await;
}

async fn next_news(
    mut rx: watch::Receiver<String>,
    rests: Option<&HeaderValue>,
    interrupt: &Interrupt,
    shared: &Arc<SharedTheme>,
) {
    let began = std::time::Instant::now();
    let mut look = HOLD;
    loop {
        let quiet = tokio::time::timeout(look, async {
            if rx.changed().await.is_err() {
                // The session is over. An answer at once would only be asked again.
                std::future::pending::<()>().await;
            }
        })
        .await
        .is_err();
        let over = rx.has_changed().is_err();
        let Some(shown) = rests.filter(|_| quiet && !over && began.elapsed() < REST) else {
            return;
        };
        if interrupt.busy_for() >= BUSY || shared_theme(shared).await.is_some_and(|theme| shown != theme.name()) {
            return;
        }
        look = LOOK;
    }
}

fn tagged_state(console: &Console, headers: &HeaderMap) -> Response {
    let mut state = console.state.lock().unwrap();
    let (rx, version) = &mut *state;
    let json = rx.borrow_and_update();
    if json.has_changed() {
        *version += 1;
    }
    let tag = format!(r#""{version}""#);
    if headers.get(header::IF_NONE_MATCH).is_some_and(|v| v == &tag) {
        (StatusCode::NOT_MODIFIED, [(header::ETAG, tag)]).into_response()
    } else {
        (
            [(header::CONTENT_TYPE, "application/json"), (header::ETAG, tag.as_str())],
            json.clone(),
        )
            .into_response()
    }
}

#[derive(Deserialize)]
struct ImageRequest {
    path: String,
}

#[derive(Deserialize)]
struct MapImageRequest {
    id: u64,
}

async fn map_image(State(console): State<Arc<Console>>, Query(query): Query<MapImageRequest>) -> Response {
    let _permit = console.reads.acquire().await.expect("semaphore owned by console");
    let images = console.images.clone();
    match crate::blocking(move || images.read(query.id)).await {
        Ok(Some(bytes)) => (
            [
                (header::CONTENT_TYPE, "image/png"),
                (header::CONTENT_DISPOSITION, "attachment"),
            ],
            bytes,
        )
            .into_response(),
        _ => StatusCode::NOT_FOUND.into_response(),
    }
}

async fn image(State(console): State<Arc<Console>>, Query(query): Query<ImageRequest>) -> Response {
    let _permit = console.reads.acquire().await.expect("semaphore owned by console");
    let reader = console.clone();
    let source = reader.art.lock().unwrap().clone();
    match crate::blocking(move || source.read(&query.path)).await {
        Ok(Ok((mime, body))) => (
            [
                (header::CONTENT_TYPE, mime),
                (header::CONTENT_DISPOSITION, "attachment"),
            ],
            body,
        )
            .into_response(),
        _ => StatusCode::NOT_FOUND.into_response(),
    }
}

#[derive(Deserialize)]
struct FontRequest {
    id: Option<u32>,
}

/// The list of fonts from packages, or the font with this number.
async fn package_fonts(State(console): State<Arc<Console>>, Query(query): Query<FontRequest>) -> Response {
    let art = console.art.lock().unwrap().clone();
    let Some(id) = query.id else {
        return axum::Json(art.fonts(crate::package_fonts::Fonts::list)).into_response();
    };
    match art.fonts(|fonts| fonts.data(id)) {
        Some(data) => data.to_vec().into_response(),
        None => StatusCode::NOT_FOUND.into_response(),
    }
}

async fn map_shaders(
    State(console): State<Arc<Console>>,
    axum::Json(request): axum::Json<crate::map_shaders::Request>,
) -> Response {
    let _permit = console.reads.acquire().await.expect("semaphore owned by console");
    let art = console.art.lock().unwrap().clone();
    let home = console.font_home.clone();
    let work = move || {
        let dir = crate::host_dir::open(&home, "shaders")?;
        crate::map_shaders::answer(&art, &dir, request)
    };
    match crate::blocking(work).await {
        Ok(Ok(entries)) => axum::Json(entries).into_response(),
        Ok(Err(error)) if error.kind() == io::ErrorKind::InvalidInput => StatusCode::CONFLICT.into_response(),
        Ok(Err(error)) => {
            eprintln!("Map shaders: {error}");
            StatusCode::INTERNAL_SERVER_ERROR.into_response()
        }
        Err(_) => StatusCode::INTERNAL_SERVER_ERROR.into_response(),
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ScrollRequest {
    generation: u64,
    revision: u64,
    before: usize,
}

impl ScrollRequest {
    /// Answers only for the same profile generation. Otherwise the reply is dropped.
    pub fn answer(
        self,
        bridge: &Bridge,
        session: &mud_client::Session,
        reply: tokio::sync::oneshot::Sender<Vec<String>>,
    ) {
        if self.generation == bridge.generation && !reply.is_closed() {
            if let Some(rows) = mud_client::snapshot::earlier(session, self.revision, self.before) {
                let _ = reply.send(rows);
            }
        }
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ForgetHistory {
    pub generation: u64,
    pub revision: u64,
    pub target: HistoryTarget,
}

#[derive(Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum HistoryTarget {
    Limit(usize),
    All,
    Index(usize),
}

async fn atlas(State(console): State<Arc<Console>>, Json(request): Json<Box<crate::atlas::Request>>) -> Response {
    let Ok(_permit) = console.reads.try_acquire() else {
        return StatusCode::TOO_MANY_REQUESTS.into_response();
    };
    let (reply, result) = tokio::sync::oneshot::channel();
    if console.input.try_send(Command::Atlas { request, reply }).is_err() {
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    }
    match tokio::time::timeout(std::time::Duration::from_secs(8), result).await {
        Ok(Ok(Some(view))) => Json(view).into_response(),
        Ok(_) => StatusCode::CONFLICT.into_response(),
        Err(_) => StatusCode::REQUEST_TIMEOUT.into_response(),
    }
}

async fn map_copy(State(console): State<Arc<Console>>, Json(request): Json<crate::map_copy::Request>) -> Response {
    let (reply, result) = tokio::sync::oneshot::channel();
    if console.input.try_send(Command::MapCopy { request, reply }).is_err() {
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    }
    match tokio::time::timeout(std::time::Duration::from_secs(30), result).await {
        Ok(Ok(Ok(message))) => Json(message).into_response(),
        Ok(Ok(Err(reason))) => (StatusCode::CONFLICT, Json(reason)).into_response(),
        _ => StatusCode::REQUEST_TIMEOUT.into_response(),
    }
}

async fn map_games(State(console): State<Arc<Console>>, Json(request): Json<crate::map_games::Request>) -> Response {
    let (reply, result) = tokio::sync::oneshot::channel();
    if console.input.try_send(Command::MapGames { request, reply }).is_err() {
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    }
    match tokio::time::timeout(std::time::Duration::from_secs(30), result).await {
        Ok(Ok(Ok(outcome))) => Json(outcome).into_response(),
        Ok(Ok(Err(reason))) => (StatusCode::CONFLICT, Json(reason)).into_response(),
        _ => StatusCode::REQUEST_TIMEOUT.into_response(),
    }
}

async fn tour(State(console): State<Arc<Console>>) -> Json<bool> {
    Json(crate::tour::offer(&console.font_home))
}

async fn variables(State(console): State<Arc<Console>>, Json(request): Json<crate::variables::Request>) -> Response {
    let (reply, result) = tokio::sync::oneshot::channel();
    if console.input.try_send(Command::Variables { request, reply }).is_err() {
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    }
    match tokio::time::timeout(std::time::Duration::from_secs(5), result).await {
        Ok(Ok(Ok(found))) => Json(found).into_response(),
        Ok(Ok(Err(reason))) => (StatusCode::CONFLICT, Json(reason)).into_response(),
        _ => StatusCode::REQUEST_TIMEOUT.into_response(),
    }
}

async fn notepad(State(console): State<Arc<Console>>, Json(request): Json<crate::notepad::Request>) -> Response {
    let (reply, result) = tokio::sync::oneshot::channel();
    if console.input.try_send(Command::Notepad { request, reply }).is_err() {
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    }
    match tokio::time::timeout(std::time::Duration::from_secs(5), result).await {
        Ok(Ok(Ok(notes))) => Json(notes).into_response(),
        Ok(Ok(Err(reason))) => (StatusCode::CONFLICT, Json(reason)).into_response(),
        _ => StatusCode::REQUEST_TIMEOUT.into_response(),
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct McpRequest {
    pub generation: u64,
    pub settings: Option<crate::mcp::Preferences>,
    pub confirmation: Option<String>,
}

async fn mcp_settings(State(console): State<Arc<Console>>, Json(request): Json<McpRequest>) -> Response {
    let opened = request.settings.is_none();
    let (reply, result) = tokio::sync::oneshot::channel();
    if console.input.try_send(Command::McpSettings { request, reply }).is_err() {
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    }
    match tokio::time::timeout(std::time::Duration::from_secs(15), result).await {
        Ok(Ok(Ok(mut view))) => {
            // Asking Tailscale can take a moment, so it happens here and not on the game thread.
            if opened && view["supported"] == true {
                view["devices"] = crate::mcp::tailnet::devices().await;
            }
            Json(view).into_response()
        }
        Ok(Ok(Err(reason))) => (StatusCode::CONFLICT, reason).into_response(),
        _ => StatusCode::REQUEST_TIMEOUT.into_response(),
    }
}

async fn automation(
    State(console): State<Arc<Console>>,
    Json(request): Json<crate::edit_automation::Request>,
) -> Response {
    let (reply, result) = tokio::sync::oneshot::channel();
    let patience = request.patience();
    if console.input.try_send(Command::Automation { request, reply }).is_err() {
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    }
    match tokio::time::timeout(patience, result).await {
        Ok(Ok(Ok(view))) => Json(view).into_response(),
        Ok(Ok(Err(reason))) => (StatusCode::CONFLICT, reason).into_response(),
        _ => StatusCode::REQUEST_TIMEOUT.into_response(),
    }
}

async fn display(State(console): State<Arc<Console>>, Json(request): Json<crate::display::Preference>) -> StatusCode {
    let (reply, result) = tokio::sync::oneshot::channel();
    if console.input.try_send(Command::Display { request, reply }).is_err() {
        return StatusCode::SERVICE_UNAVAILABLE;
    }
    match tokio::time::timeout(std::time::Duration::from_secs(5), result).await {
        Ok(Ok(true)) => StatusCode::NO_CONTENT,
        Ok(_) => StatusCode::CONFLICT,
        Err(_) => StatusCode::REQUEST_TIMEOUT,
    }
}

async fn forget_history(State(console): State<Arc<Console>>, Json(request): Json<ForgetHistory>) -> StatusCode {
    let (reply, result) = tokio::sync::oneshot::channel();
    if console
        .input
        .try_send(Command::ForgetHistory { request, reply })
        .is_err()
    {
        return StatusCode::SERVICE_UNAVAILABLE;
    }
    match tokio::time::timeout(std::time::Duration::from_secs(4), result).await {
        Ok(Ok(true)) => StatusCode::NO_CONTENT,
        Ok(_) => StatusCode::CONFLICT,
        Err(_) => StatusCode::REQUEST_TIMEOUT,
    }
}

async fn scrollback(State(console): State<Arc<Console>>, Json(request): Json<ScrollRequest>) -> Response {
    let Ok(_permit) = console.reads.try_acquire() else {
        return StatusCode::TOO_MANY_REQUESTS.into_response();
    };
    let (reply, result) = tokio::sync::oneshot::channel();
    if console.input.try_send(Command::Scrollback { request, reply }).is_err() {
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    }
    match tokio::time::timeout(std::time::Duration::from_secs(4), result).await {
        Ok(Ok(rows)) => Json(rows).into_response(),
        Ok(Err(_)) => StatusCode::CONFLICT.into_response(),
        Err(_) => StatusCode::REQUEST_TIMEOUT.into_response(),
    }
}

async fn submit(State(console): State<Arc<Console>>, Json(mut command): Json<Command>) -> Response {
    let valid_text = |text: &str| text.len() <= 8192 && !text.contains(['\r', '\n', '\0']);
    let valid_name = |name: &str| !name.is_empty() && name.len() <= 512 && !name.contains('\0');
    let valid = match &command {
        Command::Scrollback { .. }
        | Command::ForgetHistory { .. }
        | Command::Atlas { .. }
        | Command::MapCopy { .. }
        | Command::MapGames { .. }
        | Command::Notepad { .. }
        | Command::Variables { .. }
        | Command::McpSettings { .. }
        | Command::Packages { .. }
        | Command::Automation { .. }
        | Command::Display { .. } => false,
        Command::Transcript { .. } | Command::Record { .. } | Command::Focus { .. } => true,
        Command::ShareText { text, .. } => crate::sharing::valid(text),
        Command::DismissLink { id } => *id > 0,
        Command::Login { name, password } => {
            cfg!(target_os = "emscripten") && crate::saved_login::valid(name) && crate::saved_login::valid(password)
        }
        Command::Voices { names } => {
            names.len() <= 128
                && names
                    .iter()
                    .all(|n| !n.is_empty() && n.len() <= 256 && !n.chars().any(char::is_control))
        }
        Command::Media { id, status } | Command::Speech { id, status } => {
            *id > 0 && matches!(status.as_str(), "start" | "end" | "error")
        }
        Command::Button { id } | Command::Activate { id } => *id > 0,
        Command::Key {
            id, code, modifiers, ..
        } => *id > 0 && (0..=0x01ff_ffff).contains(code) && (*modifiers & !0x7e00_0000) == 0,
        Command::Send { text, .. } => valid_text(text),
        Command::MouseMenu { name, id, .. } | Command::FieldMenu { name, id } => valid_name(name) && *id > 0,
        Command::LabelLink { name, target } => valid_name(name) && valid_text(target) && target.len() <= 1024,
        Command::EditText {
            name,
            revision,
            writer,
            text,
        } => valid_name(name) && *revision > 0 && *writer > 0 && text.len() <= 8192 && !text.contains('\0'),
        Command::SubmitField { name, text } => valid_name(name) && valid_text(text),
        Command::MousePosition { .. } => true,
        Command::Resize {
            cols,
            rows,
            width,
            height,
            device,
        } => device.valid() && [*cols, *rows, *width, *height].iter().all(|&n| n > 0),
        Command::AreaGraph { .. } => true,
        Command::Search { query } => query.chars().count() <= 100 && !query.chars().any(char::is_control),
        Command::Preview { from, to, .. } => *from > 0 && *to > 0 && from != to,
        Command::MapTool { request } => request.valid(),
        Command::MapPoint {
            from,
            position,
            toggle,
            clear,
            ..
        } => {
            *from > 0
                && position.is_none_or(|xy| xy.iter().all(|n| n.is_finite()))
                && toggle.is_none_or(|id| id > 0 && position.is_some() && !*clear)
        }
        Command::RevealWindow { name, .. } => valid_name(name),
        Command::DockSizes { sizes, .. } => sizes
            .iter()
            .all(|(side, size)| mud_lua::geyser::own_windows::valid_dock(side, *size)),
        Command::OwnWindow {
            name,
            view,
            place,
            keep,
            ..
        } => {
            place.is_none_or(|place| !keep && mud_lua::geyser::own_windows::valid_place(&place))
                && match (name, view) {
                    (Some(name), None) => valid_name(name),
                    (None, Some(view)) => *view > 0,
                    _ => false,
                }
        }
        Command::Window {
            name,
            dock,
            position,
            size,
        } => {
            valid_name(name)
                && matches!(
                    dock.as_str(),
                    "top" | "bottom" | "left" | "right" | "floating" | "close"
                )
                && [position.0, position.1].iter().all(|v| (0..=65535).contains(v))
                && [size.0, size.1].iter().all(|v| (1..=65535).contains(v))
        }
        Command::ViewCamera { view, .. } => *view > 0,
        Command::Zoom { percent, .. } => (100..=250).contains(percent),
        Command::Walk { id } => *id > 0,
        Command::PauseAutomation { .. }
        | Command::StopScript { .. }
        | Command::EndMist { .. }
        | Command::SwitchOn { .. }
        | Command::CancelWalk
        | Command::Page { .. } => true,
        Command::Latest { name, .. } => name.as_deref().is_none_or(valid_name),
        Command::Step { from, to, direction } => *from > 0 && *to > 0 && direction.len() <= 4,
        Command::Link { id, choice } => {
            id.len() == 32 && id.bytes().all(|b| b.is_ascii_hexdigit()) && *choice < crate::links::MAX_ACTIONS
        }
        Command::Click { name, event, x, y } => {
            let dragged = event.drag != 0 && matches!(event.kind, PointerKind::Move | PointerKind::Release);
            let range = (if dragged { -65535 } else { 0 })..=65535;
            valid_name(name)
                && event.valid()
                && range.contains(x)
                && range.contains(y)
                && (event.drag == 0 || dragged || matches!(event.kind, PointerKind::Press | PointerKind::Double))
        }
        Command::Replay {
            action, speed, target, ..
        } => match action.as_str() {
            "idleCap" => speed.is_none() && target.is_none_or(|ms| ms <= i32::MAX as u64),
            "rewind" => speed.is_none() && target.is_some(),
            "seek" => speed.is_none() && target.is_some_and(|t| t > 0),
            _ if target.is_some() => false,
            "step" | "pause" | "play" | "forward10" | "forward60" => speed.is_none(),
            "speed" => speed.is_some_and(|s| (0.25..=32.0).contains(&s)),
            _ => false,
        },
        Command::GameLink { id, .. } | Command::PackageOffer { id, .. } | Command::MapOffer { id, .. } => *id > 0,
        Command::LinkClick { id } => *id > 0,
        Command::MapDownload
        | Command::DiscordNote { .. }
        | Command::StartupReconnect
        | Command::StopRetry
        | Command::MapPress { .. }
        | Command::MapHover { .. }
        | Command::Quit => true,
    };
    if !valid {
        return StatusCode::UNPROCESSABLE_ENTITY.into_response();
    }
    let edit = if let Command::Key { reply, .. } = &mut command {
        let (tx, rx) = tokio::sync::oneshot::channel();
        *reply = Some(tx);
        Some(rx)
    } else {
        None
    };
    if let Command::StopScript { call } = command {
        return if console.interrupt.stop(call) {
            StatusCode::NO_CONTENT
        } else {
            StatusCode::CONFLICT
        }
        .into_response();
    }
    if let Command::EndMist { call } = command {
        if console.interrupt.unstoppable() != Some(call) {
            return StatusCode::CONFLICT.into_response();
        }
        crate::end::soon(console.interrupt.clone(), call);
        return StatusCode::NO_CONTENT.into_response();
    }
    if matches!(command, Command::Quit) && !console.quitting.swap(true, Ordering::Relaxed) {
        let full = matches!(console.input.try_send(command), Err(mpsc::error::TrySendError::Full(_)));
        crate::end::follow_quit(console.interrupt.clone(), full.then(|| console.input.clone()));
        return StatusCode::NO_CONTENT.into_response();
    }
    let stop = matches!(command, Command::PauseAutomation { paused: true, .. });
    if stop {
        // The session may be deep in a script and not reading its queue. The
        // command itself still follows, to come after any earlier resume.
        console.interrupt.raise();
    }
    match console.input.try_send(command) {
        Err(mpsc::error::TrySendError::Full(_)) if stop => StatusCode::NO_CONTENT,
        Ok(()) => {
            if let Some(result) = edit {
                match tokio::time::timeout(std::time::Duration::from_secs(3), result).await {
                    Ok(Ok(Some(text))) => return Json(text).into_response(),
                    Err(_) => return StatusCode::REQUEST_TIMEOUT.into_response(),
                    _ => {}
                }
            }
            StatusCode::NO_CONTENT
        }
        Err(mpsc::error::TrySendError::Full(_)) => StatusCode::TOO_MANY_REQUESTS,
        Err(mpsc::error::TrySendError::Closed(_)) => StatusCode::GONE,
    }
    .into_response()
}

// Only open the URL freshly generated by bind(). The desktop reads stderr
// through a pipe and embeds the page itself. Headless callers also own it.
pub async fn start(art: Art, no_browser: bool, home: std::path::PathBuf, interrupt: Interrupt) -> io::Result<Bridge> {
    #[cfg(not(target_os = "emscripten"))]
    use std::io::IsTerminal;
    let (bridge, url) = bind(art, home, interrupt).await?;
    eprintln!("Console: {url}");
    #[cfg(not(target_os = "emscripten"))]
    if !no_browser && io::stderr().is_terminal() && std::env::var_os("MUD_DESKTOP_RESIZE_KEY").is_none() {
        #[cfg(unix)]
        let url = match launch_page(&url, &bridge.launch) {
            Ok((target, file)) => {
                // The opener can return before an existing browser reads the file.
                // Runtime shutdown also drops the file when the session exits.
                tokio::spawn(async move {
                    tokio::time::sleep(LAUNCH_TTL).await;
                    drop(file);
                });
                target
            }
            Err(_) => {
                eprintln!("Could not prepare a private launch page. Open the private Console URL above.");
                return Ok(bridge);
            }
        };
        #[cfg(not(unix))]
        let url = match create_launch(&url) {
            Ok((target, path)) => {
                *bridge.launch.lock().unwrap() = Some((path, std::time::Instant::now()));
                target
            }
            Err(_) => {
                eprintln!("Could not prepare launch code. Open the private Console URL above.");
                return Ok(bridge);
            }
        };
        // A successful opener can still hand a sandbox an unreadable path.
        eprintln!("Browser did not connect? Open the private Console URL above.");
        std::thread::spawn(move || {
            if !open_browser(&url) {
                eprintln!("Could not start the browser. Open the private Console URL above.");
            }
        });
    }
    Ok(bridge)
}

// Only generated loopback targets reach the Console opener. Unix hands
// off a private file path. Windows hands off the short-lived launch URL.
// Both keep the session bearer out of the opener's arguments.
type LaunchSlot = Arc<Mutex<Option<(String, std::time::Instant)>>>;

const LAUNCH_TTL: std::time::Duration = std::time::Duration::from_secs(60);

fn create_launch(url: &str) -> io::Result<(String, String)> {
    let path = format!("/launch/{}", random_secret()?);
    let (origin, _) = url
        .split_once("/#")
        .ok_or_else(|| io::Error::other("invalid console URL"))?;
    let url = format!("{origin}{path}");
    Ok((url, path))
}

async fn redeem_launch(State(console): State<Arc<Console>>, req: Request) -> Response {
    if req.method() != axum::http::Method::GET {
        return StatusCode::FORBIDDEN.into_response();
    }
    let mut slot = console.launch.lock().unwrap();
    let Some((path, created)) = slot.as_ref() else {
        return StatusCode::FORBIDDEN.into_response();
    };
    use subtle::ConstantTimeEq;
    if created.elapsed() >= LAUNCH_TTL || !bool::from(path.as_bytes().ct_eq(req.uri().path().as_bytes())) {
        return StatusCode::FORBIDDEN.into_response();
    }
    *slot = None;
    let token = console
        .authorization
        .strip_prefix("Bearer ")
        .expect("server-generated authorization");
    let target = format!("{}/#{token}", console.origin);
    (StatusCode::SEE_OTHER, [(header::LOCATION, target)]).into_response()
}

#[cfg(all(unix, not(target_os = "emscripten")))]
fn remove_stale_pages(directory: &std::path::Path) {
    use std::os::unix::fs::MetadataExt;
    let Ok(entries) = std::fs::read_dir(directory) else {
        return;
    };
    let owner = rustix::process::geteuid().as_raw();
    for entry in entries.flatten() {
        let name = entry.file_name();
        let Some(id) = name
            .to_str()
            .and_then(|s| s.strip_prefix("mist-")?.strip_suffix(".html"))
        else {
            continue;
        };
        if id.len() != 32 || !id.bytes().all(|b| b.is_ascii_hexdigit()) {
            continue;
        }
        // DirEntry metadata does not follow symlinks.
        let Ok(meta) = entry.metadata() else { continue };
        if meta.is_file()
            && meta.uid() == owner
            && meta
                .modified()
                .ok()
                .and_then(|t| t.elapsed().ok())
                .is_some_and(|age| age > LAUNCH_TTL)
        {
            let _ = std::fs::remove_file(entry.path());
        }
    }
}

#[cfg(all(unix, not(target_os = "emscripten")))]
fn launch_page(url: &str, slot: &LaunchSlot) -> io::Result<(String, tempfile::TempPath)> {
    use std::io::Write;
    use std::os::unix::fs::PermissionsExt;
    // Sandboxed browsers may see a private /tmp. Prefer the configured
    // Downloads directory, with a visible home file for home-only browsers.
    let home = dirs::home_dir().ok_or_else(|| io::Error::other("no home directory"))?;
    let downloads = dirs::download_dir().unwrap_or_else(|| home.join("Downloads"));
    let directory = if downloads.is_dir() { downloads } else { home };
    remove_stale_pages(&directory);
    let (url, path) = create_launch(url)?;
    let mut nonce = [0u8; 16];
    getrandom::fill(&mut nonce).map_err(|e| io::Error::other(e.to_string()))?;
    let name = format!("mist-{:032x}", u128::from_le_bytes(nonce));
    let mut file = tempfile::Builder::new()
        .prefix(&name)
        .rand_bytes(0)
        .suffix(".html")
        .tempfile_in(directory)?;
    file.as_file().set_permissions(std::fs::Permissions::from_mode(0o600))?;
    if file.as_file().metadata()?.permissions().mode() & 0o777 != 0o600 {
        return Err(io::Error::other("cannot make launch page private"));
    }
    let target = reqwest::Url::from_file_path(file.path()).map_err(|_| io::Error::other("invalid launch path"))?;
    write!(
        file,
        r#"<!doctype html><meta name="referrer" content="no-referrer"><meta http-equiv="refresh" content="0;url={url}">"#
    )?;
    file.flush()?;
    *slot.lock().unwrap() = Some((path, std::time::Instant::now()));
    Ok((target.into(), file.into_temp_path()))
}

/// Waits for `answer` while `open` starts the browser. None if the browser did not start.
/// `open` gets a thread, because xdg-open can run until the player closes the browser.
#[cfg(not(target_os = "emscripten"))]
pub(crate) async fn browse<T>(
    open: impl FnOnce() -> bool + Send + 'static,
    answer: impl std::future::Future<Output = T>,
) -> Option<T> {
    let (tx, started) = tokio::sync::oneshot::channel();
    std::thread::spawn(move || tx.send(open()));
    tokio::pin!(answer);
    tokio::select! {
        answer = &mut answer => return Some(answer),
        started = started => started.ok().filter(|started| *started)?,
    };
    Some(answer.await)
}

#[cfg(windows)]
pub(crate) fn open_browser(url: &str) -> bool {
    if std::env::var_os("MUD_PORTABLE_DATA").is_some() {
        return crate::browser::open(url).unwrap_or(false);
    }
    shell_open(url)
}

#[cfg(windows)]
pub(crate) fn shell_open(url: &str) -> bool {
    use std::ptr::{null, null_mut};
    use windows_sys::Win32::UI::{Shell::ShellExecuteW, WindowsAndMessaging::SW_SHOWNORMAL};
    let target: Vec<u16> = url.encode_utf16().chain([0]).collect();
    // SAFETY: target is NUL-terminated and lives through the call. Use the
    // registered default handler without running a shell command string.
    let result = unsafe { ShellExecuteW(null_mut(), null(), target.as_ptr(), null(), null(), SW_SHOWNORMAL) };
    result as usize > 32
}

#[cfg(not(windows))]
pub(crate) fn open_browser(url: &str) -> bool {
    use std::process::{Command, Stdio};
    let program = if cfg!(target_os = "macos") {
        "/usr/bin/open"
    } else {
        "xdg-open"
    };
    let mut command = Command::new(program);
    if std::env::var_os("MUD_PORTABLE_DATA").is_some() && crate::user_environment::restore(&mut command).is_err() {
        return false;
    }
    command
        .arg(url)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|status| status.success())
}

fn random_secret() -> io::Result<String> {
    let mut bytes = [0u8; 32];
    getrandom::fill(&mut bytes).map_err(|e| io::Error::other(e.to_string()))?;
    Ok(bytes.iter().map(|byte| format!("{byte:02x}")).collect())
}

pub(crate) async fn bind(
    art: Art,
    font_home: std::path::PathBuf,
    interrupt: Interrupt,
) -> io::Result<(Bridge, String)> {
    #[cfg(not(target_os = "emscripten"))]
    let listener = std::net::TcpListener::bind(("127.0.0.1", 0))?;
    #[cfg(not(target_os = "emscripten"))]
    listener.set_nonblocking(true)?;
    #[cfg(not(target_os = "emscripten"))]
    let host = listener.local_addr()?.to_string();
    // The page's own name for the console. Nothing listens on it.
    #[cfg(target_os = "emscripten")]
    let host = "mist.invalid".to_owned();
    let origin = format!("http://{host}");
    let launch = LaunchSlot::default();
    let token = random_secret()?;
    let url = format!("{origin}/#{token}");
    let (state, updates) = watch::channel("{}".to_owned());
    let (commands, input) = mpsc::channel(32);
    let images = crate::map_images::Images::default();
    let movies = Movies::default();
    let audio_files = Audio::default();
    let art = Arc::new(Mutex::new(Arc::new(art)));
    let mut console = Console {
        launch: launch.clone(),
        movies: movies.clone(),
        audio: audio_files.clone(),
        images: images.clone(),
        art: art.clone(),
        reads: tokio::sync::Semaphore::new(4),
        font_home,
        font_slot: tokio::sync::Semaphore::new(1),
        package_slot: tokio::sync::Semaphore::new(1),
        explore: Default::default(),
        host,
        origin,
        authorization: format!("Bearer {token}"),
        state: Mutex::new((updates, 0)),
        resting: tokio::sync::Semaphore::new(RESTING),
        input: commands.clone(),
        interrupt,
        quitting: AtomicBool::new(false),
        theme: Arc::new(SharedTheme::new(std::env::var_os(crate::theme::FILE).map(Into::into))),
        public_assets: Vec::new(),
    };
    let mut router = Router::new();
    for (path, mime, content) in [
        (
            "/palette.css",
            "text/css; charset=utf-8",
            include_str!("../../../ui/dist/palette.css"),
        ),
        (
            "/reader.js",
            "text/javascript; charset=utf-8",
            include_str!("../../../ui/dist/reader.js"),
        ),
        (
            "/speak.js",
            "text/javascript; charset=utf-8",
            include_str!("../../../ui/dist/speak.js"),
        ),
        (
            "/note-editor.js",
            "text/javascript; charset=utf-8",
            include_str!("../../../ui/dist/note-editor.js"),
        ),
        (
            "/notepad.js",
            "text/javascript; charset=utf-8",
            include_str!("../../../ui/dist/notepad.js"),
        ),
        (
            "/paper.js",
            "text/javascript; charset=utf-8",
            include_str!("../../../ui/dist/paper.js"),
        ),
        (
            "/files.js",
            "text/javascript; charset=utf-8",
            include_str!("../../../ui/dist/files.js"),
        ),
        (
            "/variables.js",
            "text/javascript; charset=utf-8",
            include_str!("../../../ui/dist/variables.js"),
        ),
        (
            "/tour.js",
            "text/javascript; charset=utf-8",
            include_str!("../../../ui/dist/tour.js"),
        ),
        (
            "/emoji.js",
            "text/javascript; charset=utf-8",
            include_str!("../../../ui/dist/emoji.js"),
        ),
        (
            "/health.js",
            "text/javascript; charset=utf-8",
            include_str!("../../../ui/dist/health.js"),
        ),
        (
            "/retry.js",
            "text/javascript; charset=utf-8",
            include_str!("../../../ui/dist/retry.js"),
        ),
        (
            "/stuck.js",
            "text/javascript; charset=utf-8",
            include_str!("../../../ui/dist/stuck.js"),
        ),
        (
            "/tab-gap.js",
            "text/javascript; charset=utf-8",
            include_str!("../../../ui/dist/tab-gap.js"),
        ),
        (
            "/room-data.js",
            "text/javascript; charset=utf-8",
            include_str!("../../../ui/dist/room-data.js"),
        ),
        (
            "/palette.js",
            "text/javascript; charset=utf-8",
            include_str!("../../../ui/dist/palette.js"),
        ),
        (
            "/package-manager.js",
            "text/javascript; charset=utf-8",
            include_str!("../../../ui/dist/package-manager.js"),
        ),
        (
            "/package-offer.js",
            "text/javascript; charset=utf-8",
            include_str!("../../../ui/dist/package-offer.js"),
        ),
        (
            "/map-offer.js",
            "text/javascript; charset=utf-8",
            include_str!("../../../ui/dist/map-offer.js"),
        ),
        (
            "/discord-note.js",
            "text/javascript; charset=utf-8",
            include_str!("../../../ui/dist/discord-note.js"),
        ),
        (
            "/safe-start.js",
            "text/javascript; charset=utf-8",
            include_str!("../../../ui/dist/safe-start.js"),
        ),
        (
            "/backups.js",
            "text/javascript; charset=utf-8",
            include_str!("../../../ui/dist/backups.js"),
        ),
        (
            "/package-maker.js",
            "text/javascript; charset=utf-8",
            include_str!("../../../ui/dist/package-maker.js"),
        ),
        (
            "/terrain.js",
            "text/javascript; charset=utf-8",
            include_str!("../../../ui/dist/terrain.js"),
        ),
        (
            "/atlas.js",
            "text/javascript; charset=utf-8",
            include_str!("../../../ui/dist/atlas.js"),
        ),
        (
            "/map3d.js",
            "text/javascript; charset=utf-8",
            include_str!("../../../ui/dist/map3d.js"),
        ),
        (
            "/three.min.js",
            "text/javascript; charset=utf-8",
            include_str!("../../../ui/vendor/three/three.min.js"),
        ),
        (
            "/exit-lines.js",
            "text/javascript; charset=utf-8",
            include_str!("../../../ui/dist/exit-lines.js"),
        ),
        (
            "/map-pins.js",
            "text/javascript; charset=utf-8",
            include_str!("../../../ui/dist/map-pins.js"),
        ),
        (
            "/mxp.js",
            "text/javascript; charset=utf-8",
            include_str!("../../../ui/dist/mxp.js"),
        ),
        (
            "/media.js",
            "text/javascript; charset=utf-8",
            include_str!("../../../ui/dist/media.js"),
        ),
        (
            "/light.css",
            "text/css; charset=utf-8",
            include_str!("../../../ui/dist/light.css"),
        ),
        (
            "/",
            "text/html; charset=utf-8",
            include_str!("../../../ui/dist/index.html"),
        ),
        (
            "/speech.js",
            "text/javascript; charset=utf-8",
            include_str!("../../../ui/dist/speech.js"),
        ),
        (
            "/highlight-paint.js",
            "text/javascript; charset=utf-8",
            include_str!("../../../ui/dist/highlight-paint.js"),
        ),
        (
            "/mcp.js",
            "text/javascript; charset=utf-8",
            include_str!("../../../ui/dist/mcp.js"),
        ),
        (
            "/fonts.json",
            "application/json",
            include_str!("../../../ui/dist/fonts.json"),
        ),
        (
            "/locale.js",
            "text/javascript; charset=utf-8",
            include_str!("../../../ui/dist/locale.js"),
        ),
        (
            "/icon.svg",
            "image/svg+xml",
            include_str!("../../../brand/icon-small.svg"),
        ),
        (
            "/preferences.js",
            "text/javascript; charset=utf-8",
            include_str!("../../../ui/dist/preferences.js"),
        ),
        (
            "/automation.js",
            "text/javascript; charset=utf-8",
            include_str!("../../../desktop/launcher/automation.js"),
        ),
        (
            "/automation.css",
            "text/css; charset=utf-8",
            include_str!("../../../desktop/launcher/automation.css"),
        ),
        (
            "/highlights.js",
            "text/javascript; charset=utf-8",
            include_str!("../../../ui/dist/highlights.js"),
        ),
        (
            "/boot.js",
            "text/javascript; charset=utf-8",
            include_str!("../../../ui/dist/boot.js"),
        ),
        (
            "/app.js",
            "text/javascript; charset=utf-8",
            include_str!("../../../ui/dist/app.js"),
        ),
        (
            "/own-window.js",
            "text/javascript; charset=utf-8",
            include_str!("../../../ui/dist/own-window.js"),
        ),
        (
            "/color-vision.js",
            "text/javascript; charset=utf-8",
            include_str!("../../../ui/dist/color-vision.js"),
        ),
        (
            "/widgets.js",
            "text/javascript; charset=utf-8",
            include_str!("../../../ui/dist/widgets.js"),
        ),
        (
            "/widgets.css",
            "text/css; charset=utf-8",
            include_str!("../../../ui/dist/widgets.css"),
        ),
        (
            "/style.css",
            "text/css; charset=utf-8",
            include_str!("../../../ui/dist/style.css"),
        ),
    ] {
        console.public_assets.push(path);
        router = router.route(
            path,
            get(move || async move { ([(header::CONTENT_TYPE, mime)], content) }),
        );
    }
    console.public_assets.push("/theme.js");
    let console = Arc::new(console);
    let router = router.route("/theme.js", get(theme_script));
    let router = router.route("/launch/{code}", get(redeem_launch));
    #[cfg(test)]
    let router = router
        .route("/test-private", get(|| async { StatusCode::NO_CONTENT }))
        .route(
            "/test-stall",
            post(packages::upload)
                .layer(middleware::from_fn_with_state(console.clone(), packages::limit))
                .layer(middleware::from_fn(tests::stall_body)),
        );
    let app = router
        .route("/mcp-settings", post(mcp_settings))
        .route("/package-catalogue", get(packages::catalogue))
        .route(
            "/packages",
            post(packages::operation).layer(middleware::from_fn_with_state(console.clone(), packages::limit)),
        )
        .route(
            "/package-review",
            post(packages::upload).layer(middleware::from_fn_with_state(console.clone(), packages::limit)),
        )
        .route(
            "/package-export",
            post(packages::export).layer(middleware::from_fn_with_state(console.clone(), packages::limit)),
        )
        .route("/state", get(snapshot))
        .route("/input", post(submit))
        .route(
            "/automation",
            post(automation).layer(DefaultBodyLimit::max(8 * 1024 * 1024 + 1024)),
        )
        .route(
            "/font-packs",
            get(fonts::list).post(fonts::handle).layer(DefaultBodyLimit::max(512)),
        )
        .route("/package-fonts", get(package_fonts))
        .route("/display", post(display).layer(DefaultBodyLimit::max(512 * 1024)))
        .route("/theme", post(set_theme))
        .route("/atlas", post(atlas))
        .route("/map-copy", post(map_copy))
        .route("/map-games", post(map_games))
        // JSON escapes can double the size of ordinary text.
        .route(
            "/variables",
            post(variables).layer(DefaultBodyLimit::max(crate::variables::BODY)),
        )
        .route(
            "/notepad",
            post(notepad).layer(DefaultBodyLimit::max(2 * crate::notepad::LIMIT + 1024)),
        )
        .route("/tour", post(tour))
        .route("/map-shaders", post(map_shaders))
        .route("/forget-history", post(forget_history))
        .route("/scrollback", post(scrollback))
        .route("/audio", get(audio))
        .route("/movie", get(movie))
        .route("/art", get(image))
        .route("/map-image", get(map_image))
        .layer(DefaultBodyLimit::max(64 * 1024))
        .layer(middleware::from_fn_with_state(console.clone(), guard))
        .with_state(console);
    #[cfg(target_os = "emscripten")]
    crate::web::serve(app, &url);
    #[cfg(not(target_os = "emscripten"))]
    {
        // The session's own thread can be busy with a script. The page must
        // still load and its Emergency stop must still arrive.
        let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build()?;
        std::thread::Builder::new().name("console".into()).spawn(move || {
            let served = runtime.block_on(async move {
                axum::serve(tokio::net::TcpListener::from_std(listener)?, app)
                    .with_graceful_shutdown(async move { commands.closed().await })
                    .await
            });
            if let Err(error) = served {
                eprintln!("Console server: {error}");
            }
        })?;
    }
    Ok((
        Bridge {
            launch,
            art,
            generation: 0,
            state,
            input,
            held: VecDeque::new(),
            images,
            movies,
            audio: audio_files,
        },
        url,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    use std::time::Duration;

    #[tokio::test]
    async fn typed_commands_survive_a_reload_and_clicks_do_not() {
        let (mut bridge, _) = bind(Art::new(std::path::Path::new(".")), ".".into(), Default::default())
            .await
            .unwrap();
        let (sender, input) = mpsc::channel(8);
        bridge.input = input;
        let typed = |text: &str| Command::Send {
            text: text.into(),
            secret: false,
            entry: false,
        };
        for command in [typed("north"), Command::LinkClick { id: 1 }, typed("open gate")] {
            sender.try_send(command).unwrap();
        }
        assert!(!bridge.after_reload());
        sender.try_send(typed("east")).unwrap();
        for wanted in ["north", "open gate", "east"] {
            assert!(matches!(bridge.recv().await, Some(Command::Send { text, .. }) if text == wanted));
        }
        sender.try_send(typed("west")).unwrap();
        sender.try_send(Command::Quit).unwrap();
        assert!(bridge.after_reload());
    }

    #[tokio::test]
    async fn new_routes_require_authorization_by_default() {
        let (_bridge, url) = bind(Art::new(std::path::Path::new(".")), ".".into(), Default::default())
            .await
            .unwrap();
        let (base, token) = url.split_once('#').unwrap();
        let client = reqwest::Client::builder().no_proxy().build().unwrap();
        let get = || client.get(format!("{base}test-private"));
        assert_eq!(get().send().await.unwrap().status(), 401);
        assert_eq!(get().bearer_auth(token).send().await.unwrap().status(), 204);
        for path in ["boot.js", "app.js", "style.css", "fonts.json"] {
            assert_eq!(client.get(format!("{base}{path}")).send().await.unwrap().status(), 200);
        }
        for path in ["launch/short", "launch/invalid/path", "test-private.js"] {
            assert_eq!(client.get(format!("{base}{path}")).send().await.unwrap().status(), 401);
        }
    }

    #[tokio::test]
    async fn duplicate_authorization_never_authenticates() {
        let (_bridge, url) = bind(Art::new(std::path::Path::new(".")), ".".into(), Default::default())
            .await
            .unwrap();
        let (base, token) = url.split_once('#').unwrap();
        let client = reqwest::Client::builder().no_proxy().build().unwrap();
        let good = format!("Bearer {token}");
        let good = good.as_str();
        for (first, second) in [(good, good), (good, "Bearer wrong"), ("Bearer wrong", good)] {
            let response = client
                .get(format!("{base}state"))
                .header(header::AUTHORIZATION, first)
                .header(header::AUTHORIZATION, second)
                .send()
                .await
                .unwrap();
            assert_eq!(response.status(), 401);
        }
    }

    #[derive(Clone)]
    pub(super) struct UploadTimeout(pub Duration);

    pub(super) async fn stall_body(mut req: Request, next: Next) -> Response {
        let stream = futures_util::stream::pending::<Result<axum::body::Bytes, io::Error>>();
        *req.body_mut() = axum::body::Body::from_stream(stream);
        req.extensions_mut().insert(UploadTimeout(Duration::from_millis(25)));
        next.run(req).await
    }

    #[tokio::test]
    async fn stalled_small_upload_times_out_and_releases_package_slot() {
        let (_bridge, url) = bind(Art::new(std::path::Path::new(".")), ".".into(), Default::default())
            .await
            .unwrap();
        let (base, token) = url.split_once('#').unwrap();
        let client = reqwest::Client::builder()
            .no_proxy()
            // The handler's 25 ms deadline above is what we test. Allow
            // scheduling delays on busy builders using real loopback sockets.
            .timeout(Duration::from_secs(30))
            .build()
            .unwrap();
        let post = |path: &str| client.post(format!("{base}{path}")).bearer_auth(token).body("x").send();
        let response = post("test-stall?generation=0&filename=test.zip").await.unwrap();
        assert_eq!(response.status(), 408);
        // A fresh operation reaches query validation. A held slot returns 409.
        assert_eq!(post("package-review").await.unwrap().status(), 400);
    }

    #[tokio::test]
    async fn only_the_first_matching_get_can_redeem_a_fresh_launch() {
        let (bridge, url) = bind(Art::new(std::path::Path::new(".")), ".".into(), Default::default())
            .await
            .unwrap();
        let client = reqwest::Client::builder()
            .no_proxy()
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .unwrap();
        let (target, path) = create_launch(&url).unwrap();
        let (wrong, _) = create_launch(&url).unwrap();
        let request = |method, target: &str| client.request(method, target).send();
        *bridge.launch.lock().unwrap() = Some((path.clone(), std::time::Instant::now()));
        assert_eq!(request(reqwest::Method::POST, &target).await.unwrap().status(), 401);
        assert_eq!(request(reqwest::Method::HEAD, &target).await.unwrap().status(), 403);
        assert_eq!(request(reqwest::Method::GET, &wrong).await.unwrap().status(), 403);
        let first = request(reqwest::Method::GET, &target).await.unwrap();
        assert_eq!(first.status(), 303);
        assert!(first.headers()[header::LOCATION] == url.as_str());
        assert_eq!(request(reqwest::Method::GET, &target).await.unwrap().status(), 403);

        *bridge.launch.lock().unwrap() = Some((
            path,
            std::time::Instant::now() - LAUNCH_TTL - std::time::Duration::from_secs(1),
        ));
        assert_eq!(request(reqwest::Method::GET, &target).await.unwrap().status(), 403);
    }

    #[tokio::test]
    async fn protects_session_and_tags_changes() {
        let (bridge, url) = bind(Art::new(std::path::Path::new(".")), ".".into(), Default::default())
            .await
            .unwrap();
        let (base, token) = url.split_once('#').unwrap();
        let client = reqwest::Client::builder().no_proxy().build().unwrap();
        let page = client.get(base).send().await.unwrap();
        assert_eq!(page.status(), 200);
        assert_eq!(page.headers()[header::CACHE_CONTROL], "no-store");
        assert!(page.headers().contains_key(header::CONTENT_SECURITY_POLICY));
        assert!(!page.text().await.unwrap().contains(token));
        assert_eq!(
            client.post(format!("{base}scrollback")).send().await.unwrap().status(),
            401
        );
        assert_eq!(
            client
                .post(format!("{base}forget-history"))
                .send()
                .await
                .unwrap()
                .status(),
            401
        );
        assert_eq!(
            client.post(format!("{base}map-copy")).send().await.unwrap().status(),
            401
        );
        assert_eq!(
            client.post(format!("{base}display")).send().await.unwrap().status(),
            401
        );
        assert_eq!(
            client.post(format!("{base}automation")).send().await.unwrap().status(),
            401
        );
        assert_eq!(client.post(format!("{base}atlas")).send().await.unwrap().status(), 401);
        for endpoint in [
            "mcp-settings",
            "package-review",
            "package-export",
            "packages",
            "map-shaders",
            "theme",
        ] {
            assert_eq!(
                client.post(format!("{base}{endpoint}")).send().await.unwrap().status(),
                401
            );
        }
        assert_eq!(
            client
                .get(format!("{base}package-catalogue"))
                .send()
                .await
                .unwrap()
                .status(),
            401
        );
        let shaders = client
            .post(format!("{base}map-shaders"))
            .bearer_auth(token)
            .header(header::CONTENT_TYPE, "application/json")
            .body(r#"{"paths":[]}"#);
        let shaders = shaders.send().await.unwrap();
        assert_eq!(shaders.status(), 200);
        assert_eq!(shaders.text().await.unwrap(), "[]");
        let png = || client.get(format!("{base}map-image?id=1"));
        assert_eq!(png().send().await.unwrap().status(), 401);
        assert_eq!(png().bearer_auth(token).send().await.unwrap().status(), 404);
        let get = || client.get(format!("{base}state"));
        assert_eq!(get().send().await.unwrap().status(), 401);
        assert_eq!(get().bearer_auth("bad").send().await.unwrap().status(), 401);
        for key in [header::ORIGIN, header::HOST] {
            let response = get()
                .bearer_auth(token)
                .header(key, "evil.invalid")
                .send()
                .await
                .unwrap();
            assert_eq!(response.status(), 403);
            assert!(!response.headers().contains_key(header::ACCESS_CONTROL_ALLOW_ORIGIN));
        }
        let initial = get().bearer_auth(token).send().await.unwrap();
        let tag = initial.headers()[header::ETAG].clone();
        let poll = || {
            get()
                .bearer_auth(token)
                .header(header::IF_NONE_MATCH, tag.clone())
                .send()
        };
        assert_eq!(poll().await.unwrap().status(), 304);
        bridge.state.send("[1]".into()).unwrap();
        let updated = poll().await.unwrap();
        assert_ne!(updated.headers()[header::ETAG], tag);
        assert_eq!(updated.text().await.unwrap(), "[1]");
    }

    #[tokio::test]
    async fn a_page_with_the_newest_state_waits_for_the_next() {
        let home = tempfile::tempdir().unwrap();
        let (bridge, url) = bind(Art::new(home.path()), ".".into(), Default::default())
            .await
            .unwrap();
        let (base, token) = url.split_once('#').unwrap();
        let client = reqwest::Client::builder().no_proxy().build().unwrap();
        let ask = |tag: String| {
            let request = client.get(format!("{base}state")).bearer_auth(token);
            async move {
                let began = std::time::Instant::now();
                let answer = request.header(header::IF_NONE_MATCH, tag).send().await.unwrap();
                let tag = answer.headers()[header::ETAG].to_str().unwrap().to_owned();
                (answer.status().as_u16(), tag, began.elapsed())
            }
        };
        let (status, tag, took) = ask("\"none\"".into()).await;
        assert_eq!(status, 200);
        assert!(took < HOLD, "a page without a state waited {took:?}");
        let (status, _, took) = ask(tag.clone()).await;
        assert_eq!(status, 304);
        assert!(took >= HOLD, "no news came after {took:?}");
        // News ends the wait of every page.
        let later = async {
            tokio::time::sleep(HOLD / 6).await;
            bridge.state.send("[1]".into()).unwrap();
        };
        let (one, two, ()) = tokio::join!(ask(tag.clone()), ask(tag.clone()), later);
        for (status, new, took) in [one, two] {
            assert_eq!(status, 200);
            assert_ne!(new, tag);
            assert!(took >= HOLD / 6 && took < HOLD, "news took {took:?}");
        }
        // News from between two questions does not wait at all.
        let (_, tag, _) = ask("\"none\"".into()).await;
        bridge.state.send("[2]".into()).unwrap();
        let (status, tag, took) = ask(tag).await;
        assert_eq!(status, 200);
        assert!(took < HOLD, "old news took {took:?}");
        // Pages must not ask without a pause when the session is over.
        let Bridge {
            state, input: _open, ..
        } = bridge;
        drop(state);
        let (status, _, took) = ask(tag).await;
        assert_eq!(status, 304);
        assert!(took >= HOLD, "asked again after {took:?}");
    }

    #[tokio::test]
    async fn only_some_pages_rest_at_once() {
        let home = tempfile::tempdir().unwrap();
        let (_bridge, url) = bind(Art::new(home.path()), ".".into(), Default::default())
            .await
            .unwrap();
        let (base, token) = url.split_once('#').unwrap();
        let client = reqwest::Client::builder().no_proxy().build().unwrap();
        let ask = |tag: &str| {
            let request = client.get(format!("{base}state")).bearer_auth(token);
            let request = request.header(header::IF_NONE_MATCH, tag).header(RESTS, "");
            async move {
                let began = std::time::Instant::now();
                let answer = request.send().await.unwrap();
                (
                    answer.headers()[header::ETAG].to_str().unwrap().to_owned(),
                    began.elapsed(),
                )
            }
        };
        let (tag, _) = ask("\"none\"").await;
        let rested = || async {
            let pages: tokio::task::JoinSet<_> = (0..RESTING + 4).map(|_| ask(&tag)).collect();
            pages.join_all().await.iter().filter(|(_, took)| *took >= REST).count()
        };
        assert_eq!(rested().await, RESTING);
        // Pages that go away in their rest leave their places to others.
        for _ in 0..RESTING {
            let gone = tokio::time::timeout(HOLD * 2, ask(&tag)).await;
            assert!(gone.is_err(), "the page did not rest");
        }
        tokio::time::sleep(HOLD).await;
        assert_eq!(rested().await, RESTING);
    }

    #[tokio::test]
    async fn a_resting_page_hears_all_news_and_little_else() {
        let home = tempfile::tempdir().unwrap();
        let file = home.path().join("theme");
        crate::theme::write(&file, Theme::Dark).unwrap();
        let shared = Arc::new(SharedTheme::new(Some(file)));
        let none = Arc::new(SharedTheme::new(None));
        let idle = Interrupt::default();
        let wait = |state: &watch::Sender<String>, rests: Option<&'static str>, shared: &Arc<SharedTheme>| {
            let (state, shared, idle) = (state.subscribe(), shared.clone(), idle.clone());
            async move {
                let began = std::time::Instant::now();
                let rests = rests.map(HeaderValue::from_static);
                next_news(state, rests.as_ref(), &idle, &shared).await;
                began.elapsed()
            }
        };
        let state = watch::Sender::new(String::new());
        let ended = watch::Sender::new(String::new());
        let (rested, plain, restless, other_theme, over) = tokio::join!(
            wait(&state, Some("dark"), &shared),
            wait(&state, Some(""), &none),
            wait(&state, None, &shared),
            wait(&state, Some("light"), &shared),
            async {
                let waiting = wait(&ended, Some(""), &none);
                drop(ended);
                waiting.await
            },
        );
        for took in [rested, plain] {
            assert!(took >= REST && took < REST + 3 * HOLD, "rested {took:?}");
        }
        for took in [restless, other_theme, over] {
            assert!(took >= HOLD && took < 3 * HOLD, "answered after {took:?}");
        }
        // Later than the first look, at which nothing was new.
        let late = HOLD * 2;
        let still = watch::Sender::new(String::new());
        let (news, theme, ()) = tokio::join!(
            wait(&state, Some("dark"), &shared),
            wait(&still, Some("dark"), &shared),
            async {
                tokio::time::sleep(late).await;
                state.send("[1]".into()).unwrap();
                shared.write(Theme::Light).unwrap();
            },
        );
        assert!(news >= late && news < late + HOLD / 2, "news took {news:?}");
        assert!(theme >= late && theme < late + LOOK + HOLD, "a theme took {theme:?}");
    }

    #[tokio::test]
    async fn authenticated_svg_is_sandboxed_and_missing_files_are_private() {
        let home = tempfile::tempdir().unwrap();
        let art = Art::new(home.path());
        let index = serde_json::json!({"base":"https://example.invalid/","artwork":[
            {"name":"Art","bytes":12,"sha256":"a".repeat(64),"files":{"a.svg":6}}
        ]});
        art.register(&serde_json::to_vec(&index).unwrap()).unwrap();
        let (_bridge, url) = bind(art, ".".into(), Default::default()).await.unwrap();
        let (base, token) = url.split_once('#').unwrap();
        let client = reqwest::Client::builder().no_proxy().build().unwrap();
        let mut request = reqwest::Url::parse(&format!("{base}art")).unwrap();
        request
            .query_pairs_mut()
            .append_pair("path", &format!("{}/Art/a.svg", home.path().display()));
        let get = || client.get(request.clone());
        assert_eq!(get().send().await.unwrap().status(), 401);
        assert_eq!(get().bearer_auth(token).send().await.unwrap().status(), 404);
        let root = home.path().join("Art");
        std::fs::create_dir(&root).unwrap();
        std::fs::write(root.join(".mud-asset-sha256"), "a".repeat(64)).unwrap();
        std::fs::write(root.join("a.svg"), b"<svg/>").unwrap();
        let response = get().bearer_auth(token).send().await.unwrap();
        assert_eq!(response.status(), 200);
        assert_eq!(response.headers()[header::CONTENT_TYPE], "image/svg+xml");
        assert!(response.headers()[header::CONTENT_SECURITY_POLICY]
            .to_str()
            .unwrap()
            .contains("sandbox"));
        assert_eq!(response.text().await.unwrap(), "<svg/>");
    }

    #[tokio::test]
    async fn refused_redials_stop_at_the_limit_and_manual_input_starts_fresh() {
        let reserved = tokio::net::TcpSocket::new_v4().unwrap();
        reserved.bind("127.0.0.1:0".parse().unwrap()).unwrap();
        let port = reserved.local_addr().unwrap().port().to_string();
        let home = tempfile::tempdir().unwrap();
        let mut opts = crate::parse(
            ["127.0.0.1", &port, "--web", "--no-browser"]
                .into_iter()
                .map(std::ffi::OsString::from),
        )
        .unwrap()
        .unwrap();
        opts.home = home.path().to_owned();
        let relay = crate::script_io::peers::Relay::new(false);
        let mut game = crate::prepare(&opts, &relay, None).unwrap();
        game.session
            .lua
            .load(
                r#"
            failures=0
            registerAnonymousEventHandler("sysDisconnectionEvent", function()
                failures=failures+1
                reconnect()
            end)
        "#,
            )
            .exec()
            .unwrap();
        let (bridge, url) = bind(game.art, opts.home.clone(), Default::default()).await.unwrap();
        let mut frames = bridge.state.subscribe();
        let mut console = crate::attempts::Console {
            input: Some(crate::Input::Web(bridge)),
            art: None,
            used: 0,
            delays: [0; 3],
            later: &[],
        };
        let browser = async {
            let (base, token) = url.split_once('#').unwrap();
            let client = reqwest::Client::builder().no_proxy().build().unwrap();
            for (count, action) in [(3, "startupreconnect"), (7, "quit")] {
                loop {
                    frames.changed().await.unwrap();
                    let frame = frames.borrow();
                    let snapshot: serde_json::Value = serde_json::from_str(&frame).unwrap();
                    let lines = snapshot["lines"].to_string();
                    if snapshot["startupIdle"]["canDial"] == true && lines.matches("Unable to connect").count() >= count
                    {
                        assert_eq!(lines.matches("Unable to connect").count(), count);
                        assert_eq!(
                            lines.matches("Retry limit exhausted").count(),
                            if count == 3 { 1 } else { 2 }
                        );
                        break;
                    }
                }
                let status = client
                    .post(format!("{base}input"))
                    .bearer_auth(token)
                    .header(header::CONTENT_TYPE, "application/json")
                    .body(format!(r#"{{"type":"{action}"}}"#))
                    .send()
                    .await
                    .unwrap()
                    .status();
                assert_eq!(status, 204);
            }
        };
        let dial = console.dial(
            &mut game.session,
            &mut opts,
            &mut game.downloads,
            &mut game.scripts,
            crate::attempts::Start::Retry,
        );
        let (result, ()) = tokio::time::timeout(Duration::from_secs(30), async { tokio::join!(dial, browser) })
            .await
            .unwrap();
        assert!(result.unwrap().is_none());
        assert_eq!(game.session.lua.globals().get::<i32>("failures").unwrap(), 7);
    }

    /// The server accepts and then says nothing, so the attempt itself hangs.
    #[tokio::test]
    async fn stop_trying_ends_a_scripts_wait_and_an_attempt() {
        let server = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = server.local_addr().unwrap().port().to_string();
        let home = tempfile::tempdir().unwrap();
        let mut opts = crate::parse(
            ["127.0.0.1", &port, "--tls", "--web", "--no-browser"]
                .into_iter()
                .map(std::ffi::OsString::from),
        )
        .unwrap()
        .unwrap();
        opts.home = home.path().to_owned();
        let relay = crate::script_io::peers::Relay::new(false);
        let mut game = crate::prepare(&opts, &relay, None).unwrap();
        game.session
            .lua
            .load(format!(r#"assert(connectToServer("127.0.0.1",{port},false))"#))
            .exec()
            .unwrap();
        let (bridge, url) = bind(game.art, opts.home.clone(), Default::default()).await.unwrap();
        let frames = bridge.state.subscribe();
        let mut console = crate::attempts::Console {
            input: Some(crate::Input::Web(bridge)),
            art: None,
            used: 0,
            delays: [60; 3],
            later: &[],
        };
        let browser = async {
            let (base, token) = url.split_once('#').unwrap();
            let client = reqwest::Client::builder().no_proxy().build().unwrap();
            let press = |action: &str| {
                client
                    .post(format!("{base}input"))
                    .bearer_auth(token)
                    .header(header::CONTENT_TYPE, "application/json")
                    .body(format!(r#"{{"type":"{action}"}}"#))
                    .send()
            };
            let retry = |idle: bool| {
                let snapshot: serde_json::Value = serde_json::from_str(&frames.borrow()).unwrap_or_default();
                (idle == snapshot["startupIdle"].is_object()).then(|| snapshot["retry"].clone())
            };
            let idle = async || {
                while !retry(true).is_some_and(|retry| retry.is_null()) {
                    tokio::time::sleep(Duration::from_millis(10)).await;
                }
                assert!(tokio::time::timeout(Duration::from_millis(500), server.accept())
                    .await
                    .is_err());
            };
            // The script asked for another server, which waits its turn.
            while retry(true).is_none_or(|retry| retry.is_null()) {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
            let waiting = retry(true).unwrap();
            assert_eq!((&waiting["attempt"], &waiting["of"]), (&1.into(), &3.into()));
            assert!(waiting["at"].as_u64().unwrap() > crate::attention::now() + 50_000);
            assert_eq!(press("stopretry").await.unwrap().status(), 204);
            idle().await;
            // By hand. The attempt itself hangs.
            assert_eq!(press("startupreconnect").await.unwrap().status(), 204);
            let _held = server.accept().await.unwrap();
            let dialing = retry(false).unwrap();
            assert_eq!(dialing["attempt"], 0);
            assert!(dialing["at"].is_null());
            assert_eq!(press("stopretry").await.unwrap().status(), 204);
            idle().await;
            assert_eq!(press("quit").await.unwrap().status(), 204);
        };
        let dial = console.dial(
            &mut game.session,
            &mut opts,
            &mut game.downloads,
            &mut game.scripts,
            crate::attempts::Start::Retry,
        );
        let (result, ()) = tokio::time::timeout(Duration::from_secs(15), async { tokio::join!(dial, browser) })
            .await
            .unwrap();
        assert!(result.unwrap().is_none());
    }

    #[tokio::test]
    async fn startup_idle_only_allows_redial_without_authentication() {
        use crate::startup_idle::Redial;
        for redial in [Redial::No, Redial::Player, Redial::Any] {
            let can_dial = redial != Redial::No;
            let home = tempfile::tempdir().unwrap();
            let mut opts = crate::parse(["127.0.0.1", "23"].into_iter().map(std::ffi::OsString::from))
                .unwrap()
                .unwrap();
            opts.home = home.path().to_owned();
            let relay = crate::script_io::peers::Relay::new(false);
            let mut game = crate::prepare(&opts, &relay, None).unwrap();
            game.session.lua.load("disconnect()").exec().unwrap();
            let (bridge, url) = bind(game.art, opts.home, Default::default()).await.unwrap();
            let mut frames = bridge.state.subscribe();
            let mut input = crate::Input::Web(bridge);
            let browser = async {
                frames.changed().await.unwrap();
                let (base, token) = url.split_once('#').unwrap();
                let client = reqwest::Client::builder().no_proxy().build().unwrap();
                let response = client
                    .get(format!("{base}state"))
                    .bearer_auth(token)
                    .send()
                    .await
                    .unwrap();
                let state: serde_json::Value = serde_json::from_str(&response.text().await.unwrap()).unwrap();
                assert_eq!(state["connected"], false);
                assert_eq!(state["startupIdle"]["canDial"], can_dial);
                for body in [
                    r#"{"type":"send","text":"look","secret":false}"#,
                    r#"{"type":"send","text":"/reconnect","secret":true}"#,
                    // Late, from a page that still showed a countdown.
                    r#"{"type":"stopretry"}"#,
                    r#"{"type":"startupreconnect"}"#,
                    r#"{"type":"quit"}"#,
                ] {
                    let status = client
                        .post(format!("{base}input"))
                        .bearer_auth(token)
                        .header(header::CONTENT_TYPE, "application/json")
                        .body(body)
                        .send()
                        .await
                        .unwrap()
                        .status();
                    assert_eq!(status, 204);
                }
            };
            let wait = crate::startup_idle::wait(
                &mut game.session,
                &mut input,
                &mut game.downloads,
                &mut game.scripts,
                redial,
                None,
            );
            let (ready, ()) = tokio::time::timeout(Duration::from_secs(5), async { tokio::join!(wait, browser) })
                .await
                .unwrap();
            assert_eq!(ready.unwrap() == crate::startup_idle::Wake::Manual, can_dial);
            assert!(game.session.take_output().is_empty());
            if can_dial {
                let state: serde_json::Value = serde_json::from_str(&frames.borrow()).unwrap();
                assert!(state.get("startupIdle").is_none());
                let crate::Input::Web(mut ui) = input else {
                    unreachable!()
                };
                assert!(matches!(ui.input.try_recv(), Ok(Command::Quit)));
            }
        }
    }

    /// `bind` runs on the session's runtime, which a stuck script never leaves.
    #[tokio::test]
    async fn emergency_stop_arrives_while_a_script_holds_the_session() {
        let home = tempfile::tempdir().unwrap();
        let mut session = mud_client::Session::new("test", home.path()).unwrap();
        let interrupt = Interrupt::default();
        session.watch(&interrupt).unwrap();
        let (bridge, url) = bind(Art::new(home.path()), home.path().into(), interrupt.clone())
            .await
            .unwrap();
        let press = std::thread::spawn({
            let interrupt = interrupt.clone();
            move || {
                let runtime = tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()
                    .unwrap();
                runtime.block_on(async move {
                    let (base, token) = url.split_once('#').unwrap();
                    let client = reqwest::Client::builder()
                        .no_proxy()
                        .timeout(Duration::from_secs(5))
                        .build()
                        .unwrap();
                    let stop = |paused: bool| {
                        client
                            .post(format!("{base}input"))
                            .header(header::CONTENT_TYPE, "application/json")
                            .body(format!(
                                r#"{{"type":"pauseautomation","generation":0,"paused":{paused}}}"#
                            ))
                    };
                    let state = || client.get(format!("{base}state")).bearer_auth(token);
                    let checked = async {
                        assert!(!state().send().await?.headers().contains_key("x-scripts-busy"));
                        // The same checks as for every other request.
                        assert_eq!(stop(true).send().await?.status(), 401);
                        assert_eq!(stop(true).bearer_auth("0".repeat(64)).send().await?.status(), 401);
                        let foreign = stop(true)
                            .bearer_auth(token)
                            .header(header::ORIGIN, "http://example.com");
                        assert_eq!(foreign.send().await?.status(), 403);
                        let renamed = stop(true).bearer_auth(token).header(header::HOST, "example.com");
                        assert_eq!(renamed.send().await?.status(), 403);
                        assert_eq!(stop(false).bearer_auth(token).send().await?.status(), 204);
                        assert!(!interrupt.raised());
                        // The page hears that scripts are busy, also about an unchanged state.
                        while interrupt.busy_for() < BUSY {
                            tokio::time::sleep(Duration::from_millis(50)).await;
                        }
                        let busy = state().send().await?;
                        assert!(busy.headers().contains_key("x-scripts-busy"));
                        let tag = busy.headers()[header::ETAG].clone();
                        let unchanged = state().header(header::IF_NONE_MATCH, tag).send().await?;
                        assert_eq!(unchanged.status(), 304);
                        assert!(unchanged.headers().contains_key("x-scripts-busy"));
                        // Room in the queue is not needed either.
                        for _ in 0..200 {
                            if stop(false).bearer_auth(token).send().await?.status() != 204 {
                                break;
                            }
                        }
                        assert_ne!(stop(false).bearer_auth(token).send().await?.status(), 204);
                        let pressed = std::time::Instant::now();
                        assert_eq!(stop(true).bearer_auth(token).send().await?.status(), 204);
                        Ok::<_, reqwest::Error>(pressed)
                    };
                    checked.await.map_err(|error| error.to_string())
                })
            }
        });
        // Give up instead of hanging if the stop never comes.
        std::thread::spawn({
            let interrupt = interrupt.clone();
            move || {
                std::thread::sleep(Duration::from_secs(15));
                interrupt.raise();
            }
        });
        let error = session.lua.load("while true do end").exec().unwrap_err();
        let ended = std::time::Instant::now();
        assert!(error.to_string().contains(mud_lua::interrupt::STOPPED));
        let pressed = press.join().expect("the requests").expect("the server answers");
        assert!(ended.duration_since(pressed) < Duration::from_secs(1));
        assert!(session.take_stop());
        assert_eq!(interrupt.busy_for(), Duration::ZERO);
        drop(bridge);
    }

    #[tokio::test]
    async fn commands_are_validated_and_bounded() {
        let (mut bridge, url) = bind(Art::new(std::path::Path::new(".")), ".".into(), Default::default())
            .await
            .unwrap();
        let (base, token) = url.split_once('#').unwrap();
        let client = reqwest::Client::builder().no_proxy().build().unwrap();
        let post = |json: &str| {
            client
                .post(format!("{base}input"))
                .header(header::CONTENT_TYPE, "application/json")
                .body(json.to_owned())
        };
        let quit = r#"{"type":"quit"}"#;
        assert_eq!(post(quit).send().await.unwrap().status(), 401);
        for invalid in [
            r#"{"type":"record","generation":0,"revision":0,"start":true,"path":"/tmp/x"}"#,
            r#"{"type":"record","generation":0,"start":true}"#,
            r#"{"type":"replay","action":"rewind","target":0}"#,
            r#"{"type":"replay","generation":0,"action":"idleCap","target":2147483648}"#,
            r#"{"type":"replay","generation":0,"action":"idleCap","speed":2}"#,
            r#"{"type":"replay","generation":0,"action":"rewind"}"#,
            r#"{"type":"replay","generation":0,"action":"rewind","target":0,"speed":1}"#,
            r#"{"type":"replay","generation":0,"action":"seek"}"#,
            r#"{"type":"replay","generation":0,"action":"seek","target":0}"#,
            r#"{"type":"replay","generation":0,"action":"seek","target":1000,"speed":1}"#,
            r#"{"type":"replay","generation":0,"action":"play","target":1000}"#,
            r#"{"type":"search","query":"bad\nname"}"#,
            r#"{"type":"preview","from":1,"to":1}"#,
            r#"{"type":"preview","from":2,"to":-1}"#,
            r#"{"type":"mappoint","from":1,"generation":0,"toggle":3}"#,
            r#"{"type":"mappress","click":{"room":1,"button":"back","view":"map"}}"#,
            r#"{"type":"mappress","click":{"room":1,"button":"left","view":"mini"}}"#,
            r#"{"type":"mappress","click":{"room":1,"button":"left","view":"map","name":"x"}}"#,
            r#"{"type":"maphover","room":1,"view":"mini"}"#,
            r#"{"type":"mappoint","from":1,"generation":0,"position":[0,1],"toggle":3,"clear":true}"#,
            r#"{"type":"zoom","area":1,"percent":251}"#,
            r#"{"type":"zoom","area":1,"percent":0}"#,
            r#"{"type":"walk","id":0}"#,
            r#"{"type":"link","id":"abc","choice":0}"#,
            r#"{"type":"link","id":"0123456789abcdef0123456789abcdef","choice":32}"#,
            r#"{"type":"link","id":"0123456789abcdef0123456789abcdef","choice":1,"code":"echo()"}"#,
            r#"{"type":"walk","id":3,"command":"north"}"#,
            r#"{"type":"edittext","name":"test","revision":1,"writer":0,"text":"a"}"#,
            r#"{"type":"edittext","name":"test","revision":0,"writer":1,"text":"a"}"#,
            r#"{"type":"edittext","name":"test","revision":1,"writer":1,"text":"a\u0000b"}"#,
            r#"{"type":"widgetcommand","name":"test","text":"a\nb"}"#,
            r#"{"type":"click","name":"a","x":0,"y":1,"event":{"kind":"run","button":0,"buttons":0,"gx":2,"gy":3,"dx":0,"dy":0}}"#,
            r#"{"type":"click","name":"a","x":0,"y":1,"event":{"kind":"move","button":0,"buttons":8,"gx":2,"gy":3,"dx":0,"dy":0}}"#,
            r#"{"type":"click","name":"a","x":-1,"y":1}"#,
            r#"{"type":"click","name":"a","x":65536,"y":1}"#,
            r#"{"type":"click","name":"","x":0,"y":1}"#,
            r#"{"type":"click","name":"bad\u0000name","x":1,"y":1}"#,
            r#"{"type":"ownwindow","profile":0,"name":"","place":[0,0,9,9]}"#,
            r#"{"type":"ownwindow","profile":0,"place":[0,0,9,9]}"#,
            r#"{"type":"ownwindow","profile":0,"name":"a","view":1,"place":[0,0,9,9]}"#,
            r#"{"type":"ownwindow","profile":0,"view":0}"#,
            r#"{"type":"ownwindow","profile":0,"view":1,"place":[0,0,9,9],"keep":true}"#,
            r#"{"type":"ownwindow","profile":0,"view":1,"place":[0,0,0,9]}"#,
            r#"{"type":"ownwindow","profile":0,"view":1,"place":[70000,0,9,9]}"#,
            r#"{"type":"docksizes","profile":0,"sizes":{"floating":300}}"#,
            r#"{"type":"docksizes","profile":0,"sizes":{"left":0}}"#,
            r#"{"type":"docksizes","profile":0,"sizes":{"left":300,"right":65536}}"#,
            r#"{"type":"send","text":"one\ntwo","secret":false}"#,
            r#"{"type":"send","text":"one\rtwo","secret":false}"#,
            r#"{"type":"send","text":"one"}"#,
            // Only the browser version has this form.
            r#"{"type":"login","name":"hero","password":"secret"}"#,
            r#"{"type":"resize","cols":0,"rows":20,"width":80,"height":60}"#,
        ] {
            assert_eq!(post(invalid).bearer_auth(token).send().await.unwrap().status(), 422);
        }
        let send = r#"{"type":"send","text":"go","secret":true}"#;
        assert_eq!(
            post(send)
                .bearer_auth(token)
                .header(header::ORIGIN, base.trim_end_matches('/'))
                .send()
                .await
                .unwrap()
                .status(),
            204
        );
        assert!(matches!(bridge.input.try_recv(),Ok(Command::Send{text,secret:true,..}) if text=="go"));
        for _ in 0..bridge.input.capacity() {
            assert_eq!(post(quit).bearer_auth(token).send().await.unwrap().status(), 204);
        }
        assert_eq!(post(quit).bearer_auth(token).send().await.unwrap().status(), 429);
    }
}
