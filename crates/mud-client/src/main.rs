//! Telnet, TLS and SSH terminal host. Only the main thread owns Lua and the session.
#![cfg_attr(target_os = "emscripten", allow(dead_code, unused))]
#[cfg(any(target_os = "android", test))]
mod app_update;
mod area_graph;
mod art;
mod assets;
mod atlas;
mod attempts;
mod attention;
mod auto_login;
mod backups;
mod bridge;
#[cfg(any(windows, test))]
mod browser;
mod capture;
#[cfg(not(target_os = "emscripten"))]
mod certificates;
mod chat_panel;
mod damaged;
mod destinations;
mod discord;
mod display;
mod downloads;
mod edit_automation;
#[cfg_attr(target_os = "emscripten", path = "web/end.rs")]
mod end;
mod fetch;
mod file_dialog;
mod glb;
mod health;
mod highlights;
mod host_dir;
mod inspect_map;
mod links;
mod maintenance;
mod map_copy;
mod map_games;
mod map_images;
mod map_shaders;
mod map_tools;
#[cfg_attr(target_os = "emscripten", path = "web/mcp.rs")]
mod mcp;
mod mcp_tools;
mod module_list;
mod notepad;
mod offers;
#[cfg_attr(target_os = "emscripten", path = "web/oidc.rs")]
mod oidc;
mod overlay;
mod package_export;
mod package_fonts;
mod package_list;
mod package_manager;
mod packages;
// Only a web page has this form.
#[cfg_attr(not(target_os = "emscripten"), allow(dead_code))]
mod page_login;
mod palette;
#[cfg_attr(target_os = "emscripten", path = "web/passkey.rs")]
mod passkey;
#[cfg_attr(target_os = "emscripten", allow(dead_code))]
mod passkey_site;
#[cfg(windows)]
mod power;
mod preferences;
mod profile_protocol;
mod profile_save;
mod protocols;
mod proxy;
mod reader;
mod replay;
mod room_sources;
mod roomview;
mod route;
mod screen;
mod shared_reader;
// The client only reads a login. The connection manager saves and forgets it.
mod rules_save;
#[allow(dead_code, unused_imports)]
mod saved_login;
mod script_io;
mod search;
mod sharing;
mod spec_window;
mod ssh_pins;
mod startup_idle;
mod startup_script;
mod storage;
mod stuck;
mod texts;
mod theme;
mod tour;
mod user_environment;
mod variables;
mod walking;
#[cfg(target_os = "emscripten")]
mod web;
mod widgets;
mod window;
#[cfg(windows)]
mod windows_profile;
use bridge::Command;
use rules_save::checkpoint;
#[cfg(not(target_os = "emscripten"))]
use tokio::task::spawn_blocking as blocking;
#[cfg(target_os = "emscripten")]
use web::blocking;
#[cfg(any(unix, windows))]
#[cfg_attr(target_os = "emscripten", path = "web/terminal.rs")]
mod terminal;
#[cfg_attr(target_os = "emscripten", path = "web/transport.rs")]
mod transport;

use std::env;
use std::error::Error;
use std::ffi::OsString;
use std::fs;
use std::io::{self, BufRead, Write};
use std::path::{Component, Path, PathBuf};
use std::process::ExitCode;
use std::thread;
use std::time::{Duration, Instant};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::sync::mpsc;
use tokio::time::{sleep, timeout};

use mud_client::Session;

type Result<T> = std::result::Result<T, Box<dyn Error>>;

const USAGE: &str =
    "Usage: mist-client HOST PORT [--tls | --ssh USER] [--profile NAME] [--encoding NAME] [--home DIR] [--reconnect] [--safe-start]
                 [--character NAME] [--history PATH] [--automation PATH] [--map PATH [--room ID]] [--package-list PATH] [--package PATH]... [--script PATH]

       mist-client --replay PATH [--speed FACTOR] [--replay-idle-cap SECONDS] [--web] [profile options]
       mist-client --mcp-pair PEER_IP generate|import|forget
       mist-client --mcp-bridge [--port PORT | --tailscale PLAYER_IP]
       mist --terminal --mcp-launch ASSISTANT_IP [--profile NAME] [--mcp-mode READ|LUA]
       mist-client --version
       mist-client --inspect-package PATH
       mist-client --inspect-module PATH
       mist-client --edit-automation PATH [--save REVISION]
       mist-client --startup-packages LIST [--review PATH | --pin PATH SHA256 REV | --forget NAME REV]
       mist-client --asset list --home DIR --package PATH
       mist-client --asset verify|repair NAME --home DIR --package PATH --asset-dir DIR
       mist-client --asset remove NAME --home DIR --package PATH
       mist-client --package-list PATH --forget-package NAME
       mist-client --module-list PATH --verify-modules
       mist-client --trusted-certificates
       mist-client --forget-certificate HOST PORT
       mist-client --module-list PATH --forget-module NAME

Default transport is unencrypted TCP. What you type stays visible unless the
game hides it, which only works in an interactive terminal.
--discord ID     Let trusted Lua scripts share presence via local Discord IPC
                 for this session. Preferences has a lasting switch.
--record PATH    Save incoming game data to a new private replay file
--speed FACTOR   Replay speed from 0.25 to 32 (default 1)
--replay-idle-cap SECONDS  Limit each recorded pause before speed scaling (0 skips all waits)
--web            Serve a private loopback console and open it in your browser
--no-browser     Only print the console URL (requires --web)
--tls            Connect with TLS. A certificate that fails the check needs your approval in the terminal
--passkey URL    Sign in with a browser passkey at this https sign-in site of the game (requires --tls)
--tsunami-passkey  Sign in via the Tsunami web gateway using a browser passkey (requires --tls)
--oidc FILE      Sign in with OpenID Connect in the browser, as FILE describes (requires --tls).
                 For game operators who are testing it
--saved-login    Log in with the name and password saved for this profile (Windows, Linux)
--piped-login    Log in with a name and password that the program starting this one writes to its
                 input, as one line of JSON (requires --web)
--tls-ca PATH    Use a PEM trust bundle instead of public roots (requires --tls)
--proxy KIND://HOST:PORT  Reach the game through this socks5 or http proxy, never around it
--proxy-user NAME  Sign in to the proxy, asking for its password without echo
--proxy-login    Sign in to the proxy with the login saved for this profile (Windows, Linux)
--ssh USER       Connect to an SSH game gateway using the SSH agent
--identity PATH  Use an SSH private key instead of the agent
--ssh-password   Prompt separately for the SSH password without echo
--accept-new     Record unknown SSH host keys for this profile, reject changes
--subsystem NAME Request this SSH subsystem, falling back to a shell if refused
--encoding NAME  Game text encoding (default: UTF-8)
--profile NAME   Profile name (default: default)
--home DIR       Profile directory (default: ~/.mud-client/profiles/NAME)
--safe-start     Open the game without running its scripts, triggers, aliases, timers, keys, buttons
                 or packages, so you can repair them. The next start is normal
--allow-spawn    Enable spawn(), os.execute() and io.popen() for trusted scripts
--irc            Allow Lua scripts to connect to IRC servers
--mmcp-listen IP:PORT  Permit Lua to listen for plaintext chat on this local address
--reconnect      Retry a dropped game for about 15 minutes, or three times when piped (no SSH prompts)
--log FORMAT     Start a private session transcript (text or html)
--log-timestamps Include UTC timestamps with --log
--undo-server-wrap WIDTH  Rejoin game prose wrapped at 20 to 500 columns
--character NAME Character name exposed to Lua (does not log in)
--history PATH   Save interactive commands in a profile-specific JSON file
--snapshot PATH  Restore trusted settings and Lua automation from saveProfile
--snapshot-parts LIST  Comma-separated settings,scripts,triggers,aliases,timers,keys,buttons,stopwatches
--automation PATH Load and save trusted named Lua automation as JSON
--map PATH       Read a binary, JSON or XML Mudlet map before loading packages
--room ID        Start in this room instead of the saved location (requires --map)
--package-list PATH  Restore trusted archives and remember explicit packages by SHA-256
--preload-module PATH  Load a trusted XML module or archive before packages (repeatable)
--module-list PATH  Save module order and verify trusted files by SHA-256
--module PATH    Load a trusted XML module or archive after packages (repeatable)
--package PATH   Load a trusted Mudlet archive before scripts (repeatable)
--allow-package-install PATH  Permit Lua installPackage for this trusted archive (repeatable)
--asset-dir DIR  Use local artwork and map archives listed by a trusted package
--download-assets  Allow HTTPS downloads listed by a trusted package
--script PATH    Run a trusted Lua file before the connection event

End input with EOF to exit. Piped input has a short grace period for replies.";

const SAFE_START: &str = "Safe start: none of your scripts, triggers, aliases, timers, keys, buttons or packages are running.\nYou can change or switch them off, then open the game again to use them.\n";

struct Options {
    /// Shared by the console server and every reload of the profile.
    interrupt: mud_lua::interrupt::Interrupt,
    discord: Option<u64>,
    record: Option<PathBuf>,
    replay: Option<PathBuf>,
    speed: f64,
    replay_idle_cap: Option<Duration>,
    host: String,
    port: u16,
    name: String,
    encoding: &'static str,
    log_html: Option<bool>,
    log_timestamps: bool,
    unwrap_width: Option<u16>,
    home: PathBuf,
    history: Option<PathBuf>,
    character: String,
    automation: Option<PathBuf>,
    snapshot: Option<PathBuf>,
    snapshot_scope: profile_save::review::Scope,
    map: Option<PathBuf>,
    room: Option<i32>,
    package_list: Option<PathBuf>,
    module_list: Option<PathBuf>,
    packages: Vec<PathBuf>,
    allowed_packages: packages::Allowed,
    preload_modules: Vec<PathBuf>,
    modules: Vec<PathBuf>,
    source: Option<downloads::Source>,
    web: bool,
    no_browser: bool,
    reconnect: bool,
    irc: bool,
    mmcp: Option<mud_lua::library::MmcpEndpoint>,
    allow_spawn: bool,
    /// Run none of the player's automation or packages.
    safe: bool,
    script: Option<PathBuf>,
    proxy: Option<proxy::Proxy>,
    tls: bool,
    /// Set only by the player's own flag. Nothing changes it later.
    passkey: Option<passkey_site::Site>,
    oidc: Option<oidc::Config>,
    saved_login: bool,
    /// The saved login comes through standard input, from an app that has its own store.
    piped_login: bool,
    /// What the credential store answered at the start. None: ask it for each connection.
    loaded_login: Option<auto_login::Loaded>,
    ca: Option<(String, PathBuf)>,
    ssh: Option<String>,
    identity: Option<PathBuf>,
    ssh_session: transport::DesktopSsh,
    password: bool,
    accept_new: bool,
    subsystem: Option<String>,
}

fn portable_data() -> io::Result<Option<PathBuf>> {
    match env::var_os("MUD_PORTABLE_DATA").map(PathBuf::from) {
        Some(path) if !path.is_absolute() => Err(io::Error::other("MUD_PORTABLE_DATA must be absolute")),
        path => Ok(path),
    }
}

fn profile_root() -> io::Result<PathBuf> {
    if let Some(root) = portable_data()? {
        return Ok(root);
    }
    Ok(env::home_dir()
        .ok_or_else(|| io::Error::other("no home directory found, supply --home DIR"))?
        .join(".mud-client"))
}

fn parse(mut args: impl Iterator<Item = OsString>) -> Result<Option<Options>> {
    let first = args.next().ok_or(USAGE)?;
    if first == "--help" || first == "-h" {
        return Ok(None);
    }
    let (host, port, replay) = if first == "--replay" {
        let path = args
            .next()
            .filter(|v| !v.is_empty() && !v.as_encoded_bytes().starts_with(b"--"))
            .ok_or(USAGE)?;
        ("Replay".to_string(), 0, Some(PathBuf::from(path)))
    } else {
        let host = first.into_string().map_err(|_| "invalid host name")?;
        let port = args
            .next()
            .and_then(|value| value.to_str()?.parse::<u16>().ok())
            .filter(|&port| port != 0)
            .ok_or("expected a port between 1 and 65535")?;
        (host, port, None)
    };
    let mut speed = None;
    let mut replay_idle_cap = None;
    let mut name = "default".to_owned();
    let mut log_html = None;
    let mut log_timestamps = false;
    let mut unwrap_width = None;
    let mut encoding = "UTF-8";
    let mut home = None;
    let mut history = None;
    let mut character = String::new();
    use profile_save::review::Scope;
    let mut parts = None;
    let mut snapshot = None;
    let mut automation = None;
    let mut discord = None;
    let mut record = None;
    let mut map = None;
    let mut room = None;
    let mut package_list = None;
    let mut module_list = None;
    let mut packages = vec![];
    let mut allowed_packages = packages::Allowed::default();
    let mut preload_modules = vec![];
    let mut modules = vec![];
    let mut source = None;
    let mut web = false;
    let mut no_browser = false;
    let mut allow_spawn = false;
    let mut safe = false;
    let mut irc = false;
    let mut mmcp = None;
    let mut reconnect = false;
    let mut script = None;
    let (mut passkey, mut tsunami_passkey) = (None, false);
    let mut oidc = None;
    let mut saved_login = false;
    let mut piped_login = false;
    let (mut proxy, mut proxy_user, mut proxy_login) = (None, None, false);
    let (mut tls, mut password, mut accept_new) = (false, false, false);
    let (mut ca, mut ssh, mut identity, mut subsystem) = (None, None, None, None);
    while let Some(flag) = args.next() {
        match flag.to_str() {
            Some("--download-assets") if source.is_none() => {
                source = Some(downloads::Source::Https);
                continue;
            }
            Some("--log-timestamps") if !log_timestamps => {
                log_timestamps = true;
                continue;
            }
            Some("--no-browser") => {
                no_browser = true;
                continue;
            }
            Some("--web") => {
                web = true;
                continue;
            }
            Some("--allow-spawn") => {
                allow_spawn = true;
                continue;
            }
            Some("--safe-start") => {
                safe = true;
                continue;
            }
            Some("--irc") => {
                irc = true;
                continue;
            }
            Some("--reconnect") => {
                reconnect = true;
                continue;
            }
            Some("--saved-login") => {
                saved_login = true;
                continue;
            }
            Some("--piped-login") => {
                saved_login = true;
                piped_login = true;
                continue;
            }
            Some("--proxy-login") => {
                proxy_login = true;
                continue;
            }
            Some("--tsunami-passkey") => {
                tsunami_passkey = true;
                continue;
            }
            Some("--tls") => {
                tls = true;
                continue;
            }
            Some("--ssh-password") => {
                password = true;
                continue;
            }
            Some("--accept-new") => {
                accept_new = true;
                continue;
            }
            _ => {}
        }
        let value = args
            .next()
            .filter(|v| !v.is_empty() && !v.as_encoded_bytes().starts_with(b"--"))
            .ok_or(USAGE)?;
        match flag.to_str() {
            Some("--mmcp-listen") if mmcp.is_none() && replay.is_none() => {
                mmcp = Some(
                    value
                        .to_str()
                        .and_then(|v| v.parse().ok())
                        .and_then(mud_lua::library::MmcpEndpoint::new)
                        .ok_or("expected one specific local IP address and nonzero port for MMCP")?,
                );
            }
            Some("--discord") if discord.is_none() => {
                discord = Some(
                    value
                        .to_str()
                        .and_then(discord::id)
                        .ok_or("expected a positive Discord application ID")?,
                )
            }
            Some("--record") if record.is_none() => record = Some(PathBuf::from(value)),
            Some("--replay-idle-cap") if replay_idle_cap.is_none() => {
                let seconds = value
                    .to_str()
                    .and_then(|v| v.parse::<f64>().ok())
                    .filter(|v| (0.0..=i32::MAX as f64 / 1000.0).contains(v))
                    .ok_or("replay idle cap must be between 0 and 2147483.647 seconds")?;
                replay_idle_cap = Some(Duration::from_secs_f64(seconds));
            }
            Some("--speed") if speed.is_none() => {
                speed = Some(
                    value
                        .to_str()
                        .and_then(|v| v.parse::<f64>().ok())
                        .filter(|v| (0.25..=32.0).contains(v))
                        .ok_or("replay speed must be between 0.25 and 32")?,
                )
            }
            Some("--log") if log_html.is_none() => {
                log_html = Some(match value.to_str() {
                    Some("html") => true,
                    Some("text") => false,
                    _ => return Err("--log requires text or html".into()),
                });
            }
            Some("--undo-server-wrap") if unwrap_width.is_none() => {
                unwrap_width = Some(
                    value
                        .to_str()
                        .and_then(|v| v.parse::<u16>().ok())
                        .filter(|v| (20..=500).contains(v))
                        .ok_or("server wrap width must be between 20 and 500")?,
                );
            }
            Some("--encoding") => {
                encoding = value
                    .to_str()
                    .and_then(mud_core::encoding::canonical)
                    .ok_or("unsupported game text encoding")?
            }
            Some("--profile") => name = value.into_string().map_err(|_| "invalid profile name")?,
            Some("--proxy") if proxy.is_none() => {
                proxy = Some(proxy::Proxy::parse(value.to_str().unwrap_or_default())?);
            }
            Some("--passkey") if passkey.is_none() => {
                passkey = Some(passkey_site::Site::parse(value.to_str().unwrap_or_default())?);
            }
            Some("--proxy-user") if proxy_user.is_none() => {
                proxy_user = Some(value.into_string().map_err(|_| "invalid proxy user name")?);
            }
            Some("--tls-ca") => ca = Some(PathBuf::from(value)),
            Some("--oidc") => oidc = Some(PathBuf::from(value)),
            Some("--ssh") => ssh = Some(value.into_string().map_err(|_| "invalid SSH username")?),
            Some("--subsystem") => subsystem = Some(value.into_string().map_err(|_| "invalid subsystem")?),
            Some("--identity") => identity = Some(PathBuf::from(value)),
            Some("--home") => home = Some(PathBuf::from(value)),
            Some("--asset-dir") if source.is_none() => source = Some(downloads::Source::Local(value.into())),
            Some("--history") if history.is_none() => history = Some(PathBuf::from(value)),
            Some("--character") if character.is_empty() => {
                character = value.into_string().map_err(|_| "invalid character name")?;
                if character.len() > 256 || character.chars().any(char::is_control) {
                    return Err("invalid character name".into());
                }
            }
            Some("--snapshot") if snapshot.is_none() => snapshot = Some(PathBuf::from(value)),
            Some("--snapshot-parts") if parts.is_none() => {
                let scope = Scope(
                    value
                        .to_str()
                        .ok_or("invalid snapshot categories")?
                        .split(',')
                        .map(str::to_owned)
                        .collect(),
                );
                scope.validate()?;
                parts = Some(scope);
            }
            Some("--automation") if automation.is_none() => automation = Some(PathBuf::from(value)),
            Some("--map") if map.is_none() => map = Some(PathBuf::from(value)),
            Some("--room") if room.is_none() => {
                room = Some(
                    value
                        .to_str()
                        .and_then(|s| s.parse::<i32>().ok())
                        .filter(|&id| id > 0)
                        .ok_or("expected a positive room ID")?,
                );
            }
            Some("--package-list") if package_list.is_none() => package_list = Some(PathBuf::from(value)),
            Some("--module-list") if module_list.is_none() => module_list = Some(std::path::absolute(value)?),
            Some("--preload-module") => preload_modules.push(std::path::absolute(value)?),
            Some("--module") => modules.push(std::path::absolute(value)?),
            Some("--package") => packages.push(PathBuf::from(value)),
            Some("--allow-package-install") => allowed_packages.pin(PathBuf::from(value))?,
            Some("--script") => script = Some(PathBuf::from(value)),
            _ => return Err(USAGE.into()),
        }
    }
    if host.is_empty() || host.contains(|c: char| c.is_whitespace() || c.is_control() || "[]*!?,#|@".contains(c)) {
        return Err("expected a hostname or unbracketed IP address".into());
    }
    if let Some(list) = &module_list {
        for other in [&history, &automation, &package_list].into_iter().flatten() {
            if *list == std::path::absolute(other)? {
                return Err("choose a separate module list file".into());
            }
        }
    }
    if log_timestamps && log_html.is_none() {
        return Err("--log-timestamps requires --log".into());
    }
    if room.is_some() && map.is_none() {
        return Err("--room requires --map PATH".into());
    }
    if source.is_some() && packages.is_empty() && package_list.is_none() {
        return Err("asset sources require --package PATH or --package-list PATH".into());
    }
    if replay.is_some() && (tls || ssh.is_some() || reconnect || history.is_some()) {
        return Err("replay mode does not use transport, reconnect or command history options".into());
    }
    if replay_idle_cap.is_some() && replay.is_none() {
        return Err("--replay-idle-cap requires --replay".into());
    }
    if speed.is_some() && replay.is_none() {
        return Err("--speed requires --replay".into());
    }
    if safe && (replay.is_some() || snapshot.is_some()) {
        return Err("--safe-start opens a game, not a replay or a snapshot".into());
    }
    if parts.is_some() && snapshot.is_none() {
        return Err("--snapshot-parts requires --snapshot".into());
    }
    let snapshot_scope = parts.unwrap_or_default();
    if snapshot.is_some() && snapshot_scope.replaces_all_rules() && automation.is_some() {
        return Err("choose either --snapshot or --automation".into());
    }
    if let Some(site) = passkey.take() {
        if tsunami_passkey {
            return Err("choose either --passkey or --tsunami-passkey".into());
        }
        if !tls || encoding != "UTF-8" {
            return Err("--passkey requires --tls and UTF-8".into());
        }
        passkey = Some(site.for_game(&host, port));
    }
    if tsunami_passkey {
        if !tls
            || !host.eq_ignore_ascii_case("tsunami.thebigwave.net")
            || port != 8023
            || ca.is_some()
            || encoding != "UTF-8"
        {
            return Err(
                "Tsunami passkeys require tsunami.thebigwave.net 8023 --tls with UTF-8 and standard trust".into(),
            );
        }
        passkey = Some(passkey_site::Site::tsunami());
    }
    if saved_login && (ssh.is_some() || passkey.is_some() || replay.is_some()) {
        return Err("--saved-login is for direct TLS and Telnet connections".into());
    }
    if piped_login && !web {
        return Err("--piped-login requires --web".into());
    }
    if saved_login && !piped_login && !saved_login::SUPPORTED {
        return Err("--saved-login needs Windows or Linux".into());
    }
    if oidc.is_some()
        && (!tls || ssh.is_some() || proxy.is_some() || replay.is_some() || passkey.is_some() || saved_login)
    {
        return Err("--oidc is only for direct --tls connections, without another way to sign in".into());
    }
    let oidc = oidc.map(|file| oidc::Config::load(&file, &host, port)).transpose()?;
    if let Some(proxy) = &mut proxy {
        if replay.is_some() || passkey.is_some() {
            return Err("--proxy is for game connections. Browser sign-in and replays do not use it".into());
        }
        proxy.sign_in = match (proxy_user, proxy_login) {
            (Some(_), true) => return Err("choose either --proxy-user or --proxy-login".into()),
            (Some(name), false) => proxy::SignIn::Ask(name),
            (None, true) if !saved_login::SUPPORTED => return Err("--proxy-login needs Windows or Linux".into()),
            (None, true) => proxy::SignIn::Saved,
            (None, false) => proxy::SignIn::None,
        };
    } else if proxy_user.is_some() || proxy_login {
        return Err("proxy logins require --proxy".into());
    }
    if tls && ssh.is_some() {
        return Err("choose either --tls or --ssh".into());
    }
    if no_browser && !web {
        return Err("--no-browser requires --web".into());
    }
    if history.is_some() && !web {
        #[cfg(any(unix, windows))]
        if !terminal::editor::Editor::available() {
            return Err("--history requires --web or an interactive terminal".into());
        }
        #[cfg(not(any(unix, windows)))]
        return Err("--history requires --web".into());
    }
    if ca.is_some() && !tls {
        return Err("--tls-ca requires --tls".into());
    }
    if ssh.is_none() && (identity.is_some() || password || accept_new || subsystem.is_some()) {
        return Err("SSH options require --ssh USER".into());
    }
    if reconnect && password {
        return Err("--reconnect requires non-interactive authentication".into());
    }
    if password && identity.is_some() {
        return Err("choose either --identity or --ssh-password".into());
    }
    if ssh.as_deref().is_some_and(str::is_empty) || subsystem.as_deref().is_some_and(str::is_empty) {
        return Err("empty SSH user or subsystem".into());
    }
    let mut components = Path::new(&name).components();
    if !matches!(components.next(), Some(Component::Normal(part)) if part == name.as_str()) {
        return Err("profile name must be one directory name".into());
    }
    #[cfg(windows)]
    if !windows_profile::valid(&name) {
        return Err("invalid Windows profile directory name".into());
    }
    let home = match home {
        Some(directory) => directory,
        None => profile_root()?.join("profiles").join(&name),
    };
    // Scripts read this path and may change directory. Links stay unresolved.
    let home = std::path::absolute(home)?;
    Ok(Some(Options {
        interrupt: Default::default(),
        discord,
        replay,
        record,
        speed: speed.unwrap_or(1.0),
        replay_idle_cap,
        ca: ca.map(|path| (host.clone(), path)),
        host,
        port,
        name,
        encoding,
        log_html,
        log_timestamps,
        unwrap_width,
        home,
        script,
        history,
        character,
        automation,
        snapshot,
        snapshot_scope,
        map,
        room,
        package_list,
        module_list,
        packages,
        allowed_packages,
        preload_modules,
        modules,
        source,
        web,
        no_browser,
        reconnect,
        irc,
        mmcp,
        allow_spawn,
        safe,
        proxy,
        tls,
        passkey,
        oidc,
        saved_login,
        piped_login,
        loaded_login: None,
        ssh,
        identity,
        ssh_session: Default::default(),
        password,
        accept_new,
        subsystem,
    }))
}

/// Restore only the autosaved map and the timestamped snapshots created by Lua saveMap().
/// Named exports in the same directory must never change the next launch.
fn restore_profile_map(session: &Session, home: &Path) {
    let dir = home.join("map");
    if !dir.symlink_metadata().is_ok_and(|meta| meta.is_dir()) {
        return;
    }
    let Ok(entries) = fs::read_dir(&dir) else { return };
    let mut snapshots = Vec::new();
    let mut autosave = None;
    for entry in entries.flatten() {
        let name = entry.file_name();
        let Some(name) = name.to_str() else { continue };
        if name == mud_client::map_autosave::FILE && entry.file_type().is_ok_and(|t| t.is_file()) {
            autosave = Some(entry.path());
            continue;
        }
        if map_games::is_snapshot(name) && entry.file_type().is_ok_and(|t| t.is_file()) {
            snapshots.push(entry.path());
        }
    }
    snapshots.sort_unstable();
    if let Some(path) = autosave {
        // Whichever was written last holds the player's latest changes.
        let written = |path: &Path| fs::metadata(path).and_then(|meta| meta.modified()).ok();
        let at = if snapshots.last().is_none_or(|newest| written(&path) >= written(newest)) {
            snapshots.len()
        } else {
            snapshots.len() - 1
        };
        snapshots.insert(at, path);
    }
    for path in snapshots.into_iter().rev() {
        match load_startup_map(session, &path, None) {
            Ok(()) => {
                eprintln!("Restored profile map from {}", path.display());
                break;
            }
            Err(error) => {
                eprintln!("Skipping profile map: {error}");
                if !path.ends_with(mud_client::map_autosave::FILE) {
                    continue;
                }
                // The next save would replace it.
                let mut map = session.profile.map.borrow_mut();
                let kept = match mud_core::map::file::set_autosave_aside(&mut map, &path) {
                    Ok(to) => format!("It is kept as {}.", to.display()),
                    Err(error) => format!("It stays at {}: {error}", path.display()),
                };
                drop(map);
                attempts::notice(session, &format!("\nThe saved map could not be read. {kept}\n"));
            }
        }
    }
}

fn load_startup_map(session: &Session, path: &Path, room: Option<i32>) -> Result<()> {
    use mud_core::map::{file, json};

    // CLI paths are relative to the working directory, like --script.
    let mut map = session.profile.map.borrow_mut();
    if path.extension().is_some_and(|ext| ext.eq_ignore_ascii_case("json")) {
        json::load_file(&mut map, path).map_err(|err| format!("cannot load {}: {err}", path.display()))?;
    } else if path.extension().is_some_and(|ext| ext.eq_ignore_ascii_case("xml")) {
        mud_core::map::xml::load_file(&mut map, path)
            .map_err(|err| format!("cannot load {}: {err}", path.display()))?;
    } else {
        file::load_file(&mut map, path).map_err(|err| format!("cannot load {}: {err}", path.display()))?;
    }
    if let Some(id) = room {
        if map.rooms.room(id).is_none() {
            return Err(format!("room {id} does not exist in {}", path.display()).into());
        }
        map.player_room = Some(id);
    }
    Ok(())
}

// A page has no standard input. The sender must live as long as the input.
#[cfg(target_os = "emscripten")]
fn piped_input() -> Input {
    let (tx, rx) = mpsc::channel(1);
    std::mem::forget(tx);
    Input::Terminal(rx)
}

#[cfg(not(target_os = "emscripten"))]
fn piped_input() -> Input {
    let (tx, rx) = mpsc::channel(32);
    thread::spawn(move || read_input(tx));
    Input::Terminal(rx)
}

#[cfg(not(target_os = "emscripten"))]
fn read_input(tx: mpsc::Sender<io::Result<String>>) {
    for line in io::stdin().lock().lines() {
        if tx.blocking_send(line).is_err() {
            return;
        }
    }
}

fn display(session: &mut Session, input: &Input) -> io::Result<()> {
    if matches!(input, Input::Web(_)) {
        session.drop_display();
        screen::drain_lua_errors(session);
        return Ok(());
    }
    let text = session.take_display();
    #[cfg(any(unix, windows))]
    if let Input::Interactive(tty) = input {
        if !text.is_empty() {
            tty.display(&text)?;
        }
    }
    if matches!(input, Input::Terminal(_)) && !text.is_empty() {
        let mut stdout = io::stdout().lock();
        stdout.write_all(text.as_bytes())?;
        stdout.flush()?;
    }
    screen::drain_lua_errors(session);
    Ok(())
}

fn edit_rules(
    session: &mut Session,
    generation: u64,
    storage: &mut Option<storage::Storage>,
    request: edit_automation::Request,
    reply: tokio::sync::oneshot::Sender<std::result::Result<edit_automation::View, String>>,
) {
    if !reply.is_closed() {
        request.dispatch(session, generation, storage.as_mut(), reply);
    }
}

/// The least and the most time between two screens.
const FRAMES: [Duration; 2] = [Duration::from_millis(2), Duration::from_millis(80)];

/// How long to wait after a screen that took `cost` to make. The first ones
/// after a `quiet` moment follow each other quickly, so a reply shows at once.
/// While news keeps coming the pause doubles from `last`, which saves work.
fn frame_pause(last: Duration, quiet: Duration, cost: Duration) -> Duration {
    let [least, most] = FRAMES;
    if quiet >= most {
        return least;
    }
    (last * 2).max(cost * 8).min(most)
}

/// Game text that has arrived and is not on a screen yet. A screen with only
/// the first part of it would hold up the rest, so what is there is read first.
#[derive(Default)]
struct Unshown {
    since: Option<Instant>,
    /// How often in a row nothing more was there to read.
    empty: u8,
    /// Bytes from large reads, one after the other.
    burst: usize,
}

impl Unshown {
    /// Text that takes longer than this to handle is shown in parts.
    const MOST: Duration = Duration::from_millis(8);
    /// The end of this much text at once does not wait for its turn. A steady
    /// stream comes in small reads, so it keeps the slower pace.
    const BURST: usize = 64 * 1024;
    const LARGE_READ: usize = 8 * 1024;

    fn read(&mut self) {
        self.since.get_or_insert_with(Instant::now);
        self.empty = 0;
    }

    fn received(&mut self, bytes: usize) {
        if bytes >= Self::LARGE_READ {
            self.burst += bytes;
        } else if self.burst < Self::BURST {
            self.burst = 0;
        }
    }

    fn bursting(&self) -> bool {
        self.burst >= Self::BURST
    }

    fn in_burst(&self) -> bool {
        self.bursting() && self.since.is_some()
    }

    fn burst_ended(&self) -> bool {
        self.in_burst() && self.empty >= 3
    }

    fn shown(&mut self) {
        let burst = if self.burst_ended() { 0 } else { self.burst };
        *self = Self {
            burst,
            ..Self::default()
        };
    }

    /// The socket is looked at between two of these.
    fn nothing_more(&mut self) {
        self.empty += 1;
    }

    fn wait(&self) -> bool {
        self.empty < 3 && self.since.is_some_and(|since| since.elapsed() < Self::MOST)
    }
}

async fn drive(
    session: &mut Session,
    socket: &mut dyn transport::Stream,
    input: &mut Input,
    downloads: &mut downloads::Downloads,
    scripts: &mut script_io::ScriptIo,
    storage: &mut Option<storage::Storage>,
    (recorder, mcp, login, page_login): (
        &mut capture::Capture,
        &mut mcp::Server,
        &mut Option<auto_login::AutoLogin>,
        &mut Option<page_login::PageLogin>,
    ),
) -> Result<End> {
    let mut deadline: Option<Instant> = None;
    // A burst takes few rounds of this loop, each of about two milliseconds.
    let mut buffer = vec![0u8; 64 * 1024];
    // A new connection always starts idle, even if the map survived reconnect.
    let mut walk = walking::Walk::default();
    let mut links = links::Links::default();
    let mut drag = None;
    let mut matches = serde_json::Value::Null;
    let mut next_frame = Instant::now();
    let mut frame = FRAMES[0];
    let mut unshown = Unshown::default();
    let mut last_mode = None;
    // Settings are confirmed once the page can read them, so that its next
    // click cannot act on the old ones.
    let offered = offers::wake(session);
    let mut applied: Vec<tokio::sync::oneshot::Sender<bool>> = Vec::new();
    // Rules from the page that wait until the last ones are on the disk.
    let mut held = std::collections::VecDeque::new();
    #[cfg(any(unix, windows))]
    let mut terminal = terminal::Terminal::new(matches!(input, Input::Interactive(_)));
    loop {
        #[cfg(any(unix, windows))]
        if let Some(tty) = &mut terminal {
            tty.refresh(session);
        }
        #[cfg(any(unix, windows))]
        if let Input::Interactive(tty) = input {
            tty.sync(session)?;
        }
        if session.take_stop() {
            walk.cancel();
            next_frame = Instant::now();
        }
        session.tick();
        let login_wait = login.as_mut().and_then(|login| login.tick(session, Instant::now()));
        let form_wait = page_login.as_mut().and_then(|form| form.tick(session, Instant::now()));
        screen::validate_drag(session, &mut drag);
        let walk_wait = walk.tick(session, Instant::now());
        // It says so itself, and tries again.
        let _ = checkpoint(session, storage, false);
        while !storage.as_ref().is_some_and(storage::Storage::saving) {
            let (Some((request, reply)), Input::Web(ui)) = (held.pop_front(), &*input) else {
                break;
            };
            edit_rules(session, ui.generation, storage, request, reply);
        }
        let installed = offers::tick(session);
        mcp.capture(session);
        display(session, input)?;
        let bytes = session.take_output();
        if !bytes.is_empty() {
            let written = timeout(Duration::from_secs(10), async {
                socket.write_all(&bytes).await?;
                socket.flush().await
            })
            .await;
            if let Err(error) = written.unwrap_or_else(|_| Err(io::ErrorKind::TimedOut.into())) {
                return Ok(lost(error));
            }
        }
        if installed {
            return Ok(End::OfferReset);
        }
        let controls = destinations::control(session);
        if controls.borrow().closing() {
            return Ok(End::Input);
        }
        if controls.borrow().switching() {
            return Ok(End::Reconnect);
        }
        if controls.borrow_mut().take_reset() {
            if session.remote_echo {
                eprintln!("Profile reset refused during hidden input.");
            } else {
                return Ok(End::Reset);
            }
        }
        use mud_lua::automation::wire::ConnectionRequest;
        match session.profile.automation.borrow_mut().wire.request.take() {
            Some(ConnectionRequest::Disconnect) => return Ok(End::Input),
            Some(ConnectionRequest::Reconnect) => return Ok(End::Reconnect),
            None => {}
        }
        let mut wait = session
            .profile
            .automation
            .borrow()
            .next_timer_in()
            .unwrap_or(Duration::from_secs(60));
        if let Some(remaining) = session.server_wrap_wait() {
            wait = wait.min(remaining);
        }
        if let Some(remaining) = form_wait {
            wait = wait.min(remaining);
        }
        if let Some(remaining) = login_wait {
            wait = wait.min(remaining);
        }
        if let Some(remaining) = walk_wait {
            wait = wait.min(remaining);
        }
        if let Some(remaining) = rules_save::wait(storage) {
            wait = wait.min(remaining);
        }
        if let Some(remaining) = session.map_autosave_wait() {
            wait = wait.min(remaining);
        }
        if let Some(remaining) = variables::tick(session) {
            wait = wait.min(remaining);
        }
        if preferences::tick(session) {
            wait = wait.min(rules_save::SAVING);
        }
        if let Some(ms) = session.profile.windows.borrow().main.buffer.link_wait() {
            // A timed link shows or hides with no other event to redraw it.
            wait = wait.min(Duration::from_millis(ms.max(80)));
        }
        if let Some(remaining) = attention::wait(session) {
            wait = wait.min(remaining.max(Duration::from_millis(80)));
        }
        let mut settling = false;
        if let Input::Web(ui) = &*input {
            // Coalesce bursts of socket reads. Echo-mode changes are urgent.
            let due = unshown.burst_ended() || Instant::now() >= next_frame;
            settling = if due { unshown.wait() } else { unshown.in_burst() };
            if due && !settling || last_mode != Some(session.remote_echo) {
                if session.remote_echo && last_mode != Some(true) {
                    package_manager::clear_review(session);
                }
                session.lua.set_app_data(recorder.view());
                let began = Instant::now();
                screen::publish(ui, &mut links, session, &walk, &matches);
                for reply in applied.drain(..) {
                    let _ = reply.send(true);
                }
                last_mode = Some(session.remote_echo);
                unshown.shown();
                frame = frame_pause(frame, began.saturating_duration_since(next_frame), began.elapsed());
                if unshown.bursting() {
                    // More screens of it would be old before they are drawn.
                    frame = FRAMES[1];
                }
                next_frame = Instant::now() + frame;
            } else {
                wait = wait.min(next_frame.saturating_duration_since(Instant::now()));
            }
        }
        #[cfg(any(unix, windows))]
        if let Some(tty) = &terminal {
            wait = wait.min(tty.next_check());
        }
        if let Some(end) = deadline {
            let remaining = end.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                break;
            }
            wait = wait.min(remaining);
        }
        session.at_rest();
        tokio::select! {
            Some(job) = mcp.recv() => mcp.handle(session, job),
            Some(completion) = scripts.recv() => scripts.deliver(session,completion)?,
            Some(completion) = downloads.recv() => completion.deliver(session)?,
            _ = tokio::task::yield_now(), if settling && !session.receiving() => unshown.nothing_more(),
            // The rest of an inflated read, a step at a time between inputs.
            _ = tokio::task::yield_now(), if session.receiving() => {
                if session.take_private_line() { recorder.hide_line(); }
                if let Err(error) = session.receive_step(&[], |data| recorder.append(data)) { return Ok(lost(error)); }
                unshown.read();
            }
            read = socket.read(&mut buffer), if !session.receiving() => {
                let n = match read { Ok(n) => n, Err(error) => return Ok(lost(error)) };
                if n == 0 { break; }
                unshown.received(n);
                if session.take_private_line() { recorder.hide_line(); }
                if let Err(error) = session.receive_step(&buffer[..n], |data| recorder.append(data)) { return Ok(lost(error)); }
                unshown.read();
            }
            line = input.recv(), if deadline.is_none() => match line? {
                Some(Command::Transcript{generation,revision,start,html,timestamps})=>{
                    if matches!(&*input, Input::Web(ui) if ui.generation == generation) {
                        let mut windows = session.profile.windows.borrow_mut();
                        let bg = windows.main.buffer.palette.bg;
                        windows.log.request(revision,start,html,timestamps,bg);
                        next_frame=Instant::now();
                    }
                }
                Some(Command::Record{generation,revision,start})=>{
                    if matches!(&*input, Input::Web(ui) if ui.generation == generation) {
                        recorder.request(revision,start);
                        next_frame=Instant::now();
                    }
                }
                Some(Command::Atlas{request,reply})=>{
                    if let Input::Web(ui) = &*input {
                        if !reply.is_closed() { let _ = reply.send(request.run(session,ui.generation,&mut walk)); }
                    }
                }
                Some(Command::AreaGraph{area,page}) => {
                    matches = if session.remote_echo { serde_json::Value::Null } else { area_graph::browse(session,area,page) };
                }
                Some(Command::Search{query}) => {
                    matches = if session.remote_echo || query.trim().is_empty() {
                        serde_json::Value::Null
                    } else {
                        search::search(session, query.trim())
                    };
                }
                Some(Command::Preview{from,to,walk:start}) => {
                    matches = serde_json::Value::Null;
                    if start { walk.go(session, from, to); } else { walk.preview(session, from, to); }
                }
                Some(Command::MapTool { request }) => {
                    walk.cancel();
                    if let Err(error)=request.run(session) {
                        eprintln!("Map tool: {}",error.to_string().escape_default());
                    }
                }
                Some(Command::MapPoint{generation,from,position,toggle,clear}) => roomview::point(session,generation,from,position,toggle,clear),
                Some(Command::MapPress { click }) => {
                    if !session.remote_echo {
                        mud_lua::mapper::pressed(&session.lua,&session.profile.automation);
                        if let Some(click) = click {
                            mud_lua::mapper::clicked(&session.lua,&session.profile.automation,&session.profile.map,click);
                        }
                    }
                }
                Some(Command::MapHover { room, view }) => {
                    if !session.remote_echo {
                        mud_lua::mapper::hovered(&session.lua,&session.profile.automation,&session.profile.map,room,view);
                    }
                }
                Some(Command::MouseMenu{name,id,selection})=>screen::mouse_menu(session,&name,id,selection)?,
                Some(Command::FieldMenu{name,id})=>widgets::command_menu(session,&name,id),
                Some(Command::LabelLink{name,target})=>{
                    if let Some(line)=widgets::label_link(session,&name,&target){
                        walk.cancel();
                        session.input(&line)?;
                    }
                }
                Some(Command::EditText{name,revision,writer,text}) => widgets::edit_text(session,&name,revision,writer,text),
                Some(Command::RevealWindow { profile, name }) => {
                    if !session.remote_echo && session.profile.automation.borrow().connected
                        && matches!(&*input, Input::Web(ui) if ui.generation == profile)
                    {
                        let mut windows = session.profile.windows.borrow_mut();
                        if let Some(item) = windows.widgets.dockable_mut(&name) {
                            item.visible = true;
                        }
                        drop(windows);
                        chat_panel::moved(session, &name);
                    }
                }
                Some(Command::OwnWindow { profile, name, view, place, keep }) => {
                    if matches!(&*input, Input::Web(ui) if ui.generation == profile) {
                        use mud_lua::geyser::own_windows::Change;
                        let change = match place {
                            Some(place) => Change::Out(place),
                            None if keep => Change::Parked,
                            None => Change::Back,
                        };
                        widgets::own_window(session, name, view, change);
                    }
                }
                Some(Command::DockSizes { profile, sizes }) => {
                    if matches!(&*input, Input::Web(ui) if ui.generation == profile) {
                        if let Err(error) = session.profile.windows.borrow_mut().set_dock_sizes(sizes) {
                            eprintln!("Dock size: {error}");
                        }
                    }
                }
                Some(Command::Window{name,dock,position,size}) => {
                    if !session.remote_echo {
                        if let Err(error)=mud_lua::geyser::adjust_user_window(&session.lua,&session.profile.windows,&name,&dock,position,size) {
                            eprintln!("Lua user window: {}",error.to_string().escape_default());
                        }
                        chat_panel::moved(session,&name);
                    }
                }
                Some(Command::ViewCamera{profile,generation,view,action}) => {
                    if matches!(&*input, Input::Web(ui) if ui.generation == profile) {
                        roomview::adjust_view(session,generation,view,action);
                    }
                }
                Some(Command::Zoom{area,percent}) => roomview::zoom(session,area,percent),
                Some(Command::Walk{id}) => walk.start(session, id),
                Some(Command::CancelWalk) => walk.cancel(),
                Some(Command::PauseAutomation{generation,paused}) => {
                    if pause_automation(session,input,generation,paused) {
                        if paused { walk.cancel(); }
                        next_frame = Instant::now();
                    }
                }
                Some(Command::SwitchOn{call}) => {
                    if switch_on(session,call) { next_frame = Instant::now(); }
                }
                Some(Command::McpSettings{request,reply})=>{
                    if !reply.is_closed() {
                        let result = if session.remote_echo || !matches!(&*input, Input::Web(ui) if ui.generation == request.generation) {
                            Err("Profile changed or input is hidden. Reopen Preferences.")
                        } else if let Some(edit) = request.settings {
                            if edit.enabled && edit.lua && request.confirmation.as_deref() != Some("LUA") {
                                Err("Confirm Lua access first.")
                            } else {
                                mcp.configure(edit).await
                            }
                        } else {
                            Ok(mcp.status())
                        };
                        let _ = reply.send(result);
                    }
                }
                Some(Command::Packages{generation,request,reply})=>{
                    if !reply.is_closed() {
                        if session.remote_echo || !matches!(&*input, Input::Web(ui) if ui.generation == generation) {
                            let _ = reply.send(Err("Profile changed or input is hidden. Reopen the package manager.".into()));
                        } else {
                            match package_manager::run(session,request) {
                                Ok((view,true)) => return Ok(End::PackageReset(reply,view)),
                                Ok((view,false)) => { let _ = reply.send(Ok(view)); }
                                Err(error) => { let _ = reply.send(Err(error)); }
                            }
                        }
                    }
                }
                Some(Command::Automation{request,reply})=>{
                    if request.saves() && (!held.is_empty() || storage.as_ref().is_some_and(storage::Storage::saving)) {
                        held.push_back((request, reply));
                    } else if let Input::Web(ui) = &*input {
                        edit_rules(session,ui.generation,storage,request,reply);
                    }
                }
                Some(Command::Display{request,reply})=>{
                    if let Input::Web(ui) = &*input {
                        if !reply.is_closed() {
                            if request.apply(session,ui.generation) {
                                applied.push(reply);
                                next_frame=Instant::now();
                            } else { let _ = reply.send(false); }
                        }
                    }
                }
                Some(Command::MapCopy{request,reply})=>{
                    if let Input::Web(ui) = &*input {
                        if !reply.is_closed() { let _ = reply.send(request.save(session,ui.generation)); }
                    }
                }
                Some(Command::MapGames{request,reply})=>{
                    if let Input::Web(ui) = &*input {
                        if !reply.is_closed() { let _ = reply.send(request.run(session,ui.generation)); }
                    }
                }
                Some(Command::Variables{request,reply})=>{
                    if let Input::Web(ui) = &*input {
                        if !reply.is_closed() { let _ = reply.send(request.run(session,ui.generation)); }
                    }
                }
                Some(Command::Notepad{request,reply})=>{
                    if !reply.is_closed() { let _ = reply.send(request.run(session)); }
                }
                Some(Command::ForgetHistory{request,reply})=>{
                    if let Input::Web(ui) = &*input {
                        let ok = !reply.is_closed() && ui.generation == request.generation
                            && preferences::edit_history(session,request.revision,request.target);
                        let _ = reply.send(ok);
                    }
                }
                Some(Command::Scrollback{request,reply})=>{
                    if let Input::Web(ui) = &*input { request.answer(ui,session,reply); }
                }
                Some(Command::Page{revision,to})=>screen::page(session,revision,to),
                Some(Command::Latest{revision,name})=>screen::latest(session,revision,name.as_deref()),
                Some(Command::Send{text,..}) if !matches!(input,Input::Web(_)) && offers::typed(session,&text) => {}
                Some(Command::Send{text,secret,entry}) => {
                    walk.cancel();
                    if let Some(login) = login { login.cancel(session); }
                    if let Some(form) = page_login { form.typed((!secret).then_some(&*text)); }
                    if matches!(input,Input::Terminal(_)) || secret==session.remote_echo {
                        if entry && !secret && !session.remote_echo && !mud_client::auth::credential_command(&text) { screen::submitted(session,"main"); preferences::record(session,&text); }
                        session.input(&text)?;
                        if !secret { session.profile.windows.borrow_mut().main.buffer.link_hint_input(); }
                    } else {
                        eprintln!("Input mode changed. Discarded stale command.");
                    }
                }
                Some(Command::Login{name,password}) => {
                    if let Some(form) = page_login {
                        let password = zeroize::Zeroizing::new(password);
                        form.submit(saved_login::Login { name, password }, Instant::now());
                    }
                }
                Some(Command::SubmitField{name,text}) => {
                    walk.cancel();
                    if let Some(login) = login { login.cancel(session); }
                    if let Err(error) = screen::submit_widget(session,&name,&text) {
                        eprintln!("Lua command: {}",error.to_string().escape_default());
                    }
                }
                Some(Command::Step{from,to,direction}) => {
                    walk.cancel();
                    if let Some(command) = roomview::step(session,from,to,&direction) {
                        session.input(command)?;
                    }
                }
                Some(Command::Link{id,choice}) => {
                    if let Some(action) = links.resolve(session,&id,choice) {
                        walk.cancel();
                        if let Err(error) = action.run(session) {
                            eprintln!("Lua link: {}",error.to_string().escape_default());
                        }
                        session.player_sent();
                    }
                }
                Some(Command::ShareText{revision,text})=>crate::sharing::import(session,revision,text),
                Some(Command::DismissLink{id})=>crate::sharing::dismiss(session,id),
                Some(Command::Focus{focused})=>attention::focus(session,focused),
                Some(Command::Voices{names})=>session.profile.automation.borrow_mut().speech.voices(names),
                Some(Command::Media{id,status})=>mud_lua::automation::media::report(&session.lua,&session.profile.automation,id,&status),
                Some(Command::Speech{id,status})=>mud_lua::automation::speech::report(&session.lua,&session.profile.automation,id,&status),
                Some(Command::Button{id}) if !session.remote_echo => {
                    match mud_lua::automation::buttons::activate(&session.lua,&session.profile.automation,id){
                        Ok(true)=>walk.cancel(),
                        Ok(false)=>{},
                        Err(e)=>session.profile.automation.borrow_mut().errors.push(e.to_string()),
                    }
                    session.player_sent();
                }
                Some(Command::Button{..})=>{},
                Some(Command::Activate{id}) => {
                    let active = !session.remote_echo && session.profile.automation.borrow().connected && !session.profile.automation.borrow().paused;
                    if active && mud_lua::automation::commands::activate(&session.lua,&session.profile.automation,id) { walk.cancel(); }
                    session.player_sent();
                }
                Some(Command::Key{id,code,modifiers,reply}) => {
                    if !session.remote_echo && session.profile.automation.borrow().connected {
                        match mud_lua::automation::dispatch_key_with_edit(&session.lua,&session.profile.automation,id,code,modifiers) {
                            Ok((true, edit)) => {
                                walk.cancel();
                                if let Some(reply) = reply { let _ = reply.send(edit); }
                            }
                            Ok((false, _)) => {}
                            Err(error) => eprintln!("Lua key: {}",error.to_string().escape_default()),
                        }
                        session.player_sent();
                    }
                }
                Some(Command::Click{name,x,y,event}) => {
                    let activates = event.kind.activates();
                    if activates { walk.cancel(); }
                    if !session.remote_echo {
                        if let Err(error)=screen::pointer(session,&mut drag,&name,x,y,event) {
                            eprintln!("Lua click: {}",error.to_string().escape_default());
                        }
                        if activates { session.player_sent(); }
                    }
                }
                Some(Command::MousePosition{x,y}) => screen::mouse_position(session,x,y),
                Some(Command::Resize{cols,rows,width,height,device}) => {
                    screen::resize(session,cols,rows,width,height,device)?;
                }
                // A delayed startup action must never become a game command.
                Some(Command::StartupReconnect | Command::StopRetry | Command::StopScript{..} | Command::EndMist{..} | Command::Replay{..})=>{},
                Some(Command::GameLink{id,accept})=>destinations::respond(session,id,accept),
                Some(Command::PackageOffer{id,answer})=>offers::respond(session,id,answer),
                Some(Command::MapOffer{id,answer})=>offers::maps::respond(session,id,answer),
                Some(Command::MapDownload)=>offers::maps::open(session),
                Some(Command::DiscordNote{keep})=>discord::answer(session,keep),
                Some(Command::LinkClick{id}) => if !session.remote_echo {
                    session.profile.windows.borrow_mut().main.buffer.link_hint_click(id);
                },
                Some(Command::Quit) => return Ok(End::Input),
                None => deadline = Some(Instant::now() + Duration::from_secs(1)),
            },
            () = offered.notified() => {}
            _ = sleep(wait) => {}
        }
    }
    Ok(if deadline.is_some() {
        End::Input
    } else if session.leaving() {
        End::Left
    } else {
        End::Closed
    })
}

/// The page's Emergency stop and Resume automation. True if it changed anything.
fn pause_automation(session: &Session, input: &Input, generation: u64, paused: bool) -> bool {
    let current = matches!(input, Input::Web(ui) if ui.generation == generation);
    {
        let mut state = session.profile.automation.borrow_mut();
        // A stop pressed after this resume still wins.
        let refused = !paused && (session.remote_echo || state.interrupt.raised());
        if !current || refused || state.paused == paused {
            return false;
        }
        state.paused = paused;
    }
    if !paused {
        mud_lua::automation::run_saved_scripts(&session.lua, &session.profile.automation);
    }
    true
}

/// Turns on an item again that "Stop this script" switched off.
fn switch_on(session: &Session, call: u64) -> bool {
    // As with Resume automation, no script starts while the game hides input.
    !session.remote_echo && mud_lua::automation::release(&session.lua, &session.profile.automation, call)
}

enum Input {
    #[cfg(any(unix, windows))]
    Interactive(Box<terminal::editor::Editor>),
    Terminal(mpsc::Receiver<io::Result<String>>),
    Web(bridge::Bridge),
}
impl Input {
    async fn recv(&mut self) -> io::Result<Option<Command>> {
        match self {
            #[cfg(any(unix, windows))]
            Self::Interactive(tty) => tty.recv().await,
            Self::Terminal(rx) => Ok(rx.recv().await.transpose()?.map(|text| Command::Send {
                text,
                secret: false,
                entry: false,
            })),
            Self::Web(ui) => Ok(ui.recv().await),
        }
    }
    fn is_closed(&self) -> bool {
        match self {
            #[cfg(any(unix, windows))]
            Self::Interactive(_) => false,
            Self::Terminal(rx) => rx.is_closed(),
            Self::Web(ui) => ui.input.is_closed(),
        }
    }
}
enum End {
    Reset,
    PackageReset(bridge::PackageReply, serde_json::Value),
    /// A package the game offered was saved.
    OfferReset,
    Reconnect,
    Input,
    Closed,
    /// Closed after a command of the player to leave, such as `quit`.
    Left,
    Dropped(io::Error),
}

/// Any trouble on an open connection ends that connection, never the client.
fn lost(error: io::Error) -> End {
    use io::ErrorKind::*;
    End::Dropped(match error.kind() {
        // The TLS library's own text sends the player to its manual.
        UnexpectedEof => io::Error::new(UnexpectedEof, "the server closed the connection unexpectedly"),
        // Damaged compression, an endless line or a broken TLS record. The
        // state of the stream is unknown, so only a new connection can help.
        InvalidData => io::Error::new(
            InvalidData,
            format!("the game sent data that could not be read ({error})"),
        ),
        _ => error,
    })
}

// Keep consuming stdin during the entire gap, including authentication.
// EOF cancels the pending connection. Never send queued lines to a new login.
enum Offline<T> {
    Done(T),
    Closed,
    Stopped,
}

/// Passes commands about notes on to `notes`, since those need no game.
async fn offline<T>(
    input: &mut Input,
    notes: mpsc::UnboundedSender<Command>,
    future: impl std::future::Future<Output = T>,
) -> io::Result<Offline<T>> {
    tokio::pin!(future);
    loop {
        tokio::select! {
            biased;
            line = input.recv() => match line? {
                None | Some(Command::Quit) => return Ok(Offline::Closed),
                Some(Command::StopRetry) => return Ok(Offline::Stopped),
                Some(command @ Command::Notepad { .. }) => {
                    let _ = notes.send(command);
                }
                Some(_) => eprintln!("Disconnected. Input discarded."),
            },
            result = &mut future => return Ok(Offline::Done(result)),
        }
    }
}

// Offline maintenance has no default profile and never runs package scripts.
fn maintain_asset(args: &[OsString]) -> Result<()> {
    let (action, name, options) = match args {
        [action, options @ ..] if action == "list" => ("list", "", options),
        [action, name, options @ ..] => (
            action.to_str().ok_or(USAGE)?,
            name.to_str().ok_or("invalid bundle name")?,
            options,
        ),
        _ => return Err(USAGE.into()),
    };
    let (mut home, mut package, mut source) = (None, None, None);
    let mut options = options;
    while let [flag, path, rest @ ..] = options {
        if path.is_empty() {
            return Err(USAGE.into());
        }
        let path = Some(Path::new(path));
        match flag.to_str() {
            Some("--home") if home.is_none() => home = path,
            Some("--package") if package.is_none() => package = path,
            Some("--asset-dir") if source.is_none() => source = path,
            _ => return Err(USAGE.into()),
        }
        options = rest;
    }
    if !options.is_empty()
        || !matches!(
            (action, source),
            ("verify" | "repair", Some(_)) | ("remove" | "list", None)
        )
    {
        return Err(USAGE.into());
    }
    maintenance::run(home.ok_or(USAGE)?, package.ok_or(USAGE)?, source, action, name)
}

struct Startup {
    session: Session,
    storage: Option<storage::Storage>,
    scripts: script_io::ScriptIo,
    downloads: downloads::Downloads,
    art: art::Art,
    recording: Option<replay::Recording>,
}

fn configure_transcript(session: &Session, options: &Options) -> Result<()> {
    let mut settings = std::collections::BTreeMap::new();
    if let Some(width) = options.unwrap_width {
        settings.insert("undoServerWrapWidth".into(), width.into());
        settings.insert("undoServerWrap".into(), true.into());
    }
    if let Some(html) = options.log_html {
        settings.insert("logInHTML".into(), html.into());
        settings.insert("logTimestamps".into(), options.log_timestamps.into());
    }
    if !settings.is_empty() {
        profile_save::restore_settings(session, settings)?;
    }
    if options.log_html.is_some() {
        let start: mlua::Function = session.lua.globals().get("startLogging")?;
        let (ok, message): (bool, String) = start.call(true)?;
        if !ok {
            return Err(message.into());
        }
        eprintln!("{message}. Keep this file private.");
    }
    Ok(())
}

fn prepare(options: &Options, relay: &script_io::peers::Relay, previous: Option<&Session>) -> Result<Startup> {
    prepare_session(options, relay, previous, None)
}

impl Options {
    /// Each sign-in opens a browser, so only the player may start one.
    fn signs_in_with_browser(&self) -> bool {
        self.passkey.is_some() || self.oidc.is_some()
    }

    /// What the next connection uses, unless the server refuses the SSH subsystem.
    fn expected_transport(&self) -> mud_client::Transport {
        match (&self.ssh, &self.subsystem) {
            (Some(_), Some(_)) => mud_client::Transport::SshSubsystem,
            (Some(_), None) => mud_client::Transport::SshShell,
            _ if self.tls => mud_client::Transport::Tls,
            #[cfg(target_os = "emscripten")]
            _ if web::encrypted(&self.host, self.port) => mud_client::Transport::Tls,
            _ => mud_client::Transport::Telnet,
        }
    }
}

struct ProfileHome(PathBuf);

fn prepare_session(
    options: &Options,
    relay: &script_io::peers::Relay,
    previous: Option<&Session>,
    rewind: Option<(&replay::Recording, Option<&storage::Storage>)>,
) -> Result<Startup> {
    // Scripts may write here as soon as they load. Existing folders keep their mode.
    let mut builder = fs::DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
    builder
        .create(&options.home)
        .map_err(|e| format!("cannot create profile directory {}: {e}", options.home.display()))?;
    let mut session = Session::new_with_spawn(&options.name, &options.home, options.allow_spawn)?;
    session.watch(&options.interrupt)?;
    session.profile.automation.borrow_mut().safe = options.safe;
    if std::env::var("MIST_DEFER_MAPPER").as_deref() == Ok("1") {
        session.profile.defer_mapper(&session.lua);
    }
    session
        .lua
        .set_app_data(ProfileHome(std::path::absolute(&options.home)?));
    session.profile.automation.borrow_mut().set_encoding(options.encoding);
    if options.web || mud_lua::automation::media::null_audio_enabled() {
        session.profile.automation.borrow_mut().media.home = Some(std::path::absolute(&options.home)?);
    }
    if options.web {
        protocols::register(&session, &options.home)?;
        // Before the display preferences, which switch it.
        chat_panel::register(&session, &options.home)?;
        if let Err(e) = palette::register(&session, &options.home) {
            eprintln!("Ignoring unavailable action palette settings: {e}");
        }
        if let Err(e) = room_sources::register(&session, &options.home) {
            eprintln!("Ignoring unavailable room source settings: {e}");
        }
        if let Err(e) = highlights::register(&session, &options.home) {
            eprintln!("Ignoring unavailable highlight settings: {e}");
        }
        if let Err(e) = display::register(&session, &options.home) {
            eprintln!("Ignoring unavailable display preferences: {e}");
        }
        if let Err(e) = notepad::register(&session, &options.home) {
            eprintln!("Ignoring unavailable notes: {e}");
        }
        texts::register(&session, &options.home)?;
        session
            .lua
            .set_app_data(map_copy::Directory(std::path::absolute(&options.home)?.join("map")));
        session.lua.set_app_data(map_games::Source {
            home: std::path::absolute(&options.home)?,
            profile: options.name.clone(),
        });
    }
    session.profile.automation.borrow_mut().speech.terminal = !options.web;
    let playback = replay::Startup::register(
        &session,
        options.replay.as_deref(),
        &options.home,
        rewind.map(|(data, _)| data),
    )?;
    attention::register(&session, options.web)?;
    discord::register(&session, options.discord)?;
    file_dialog::register(&session, &options.home, options.web)?;
    sharing::register(&session, options.web)?;
    window::register(&session, options.web)?;
    if let Some(old) = previous {
        discord::carry(old, &session);
        preferences::flush(old);
    }
    preferences::register(&session, options)?;
    let controls = destinations::register(&session, options)?;
    if rewind.is_some() {
        controls.borrow_mut().replay();
    }
    session.profile.automation.borrow_mut().wire.interactive_login = options.password;
    let source = if previous.is_none() {
        options.snapshot.as_deref()
    } else {
        None
    };
    let partial = options.snapshot.is_some() && !options.snapshot_scope.replaces_all_rules();
    // A reload keeps the rules in use and the first storage guard, and a rewind
    // starts from the same file, so neither may touch it.
    let rules = |path: &Path| match (previous, rewind) {
        (None, Some((_, None))) => Ok(None),
        (None, None) => damaged::open_rules(&session, path),
        _ => storage::Storage::open(path)
            .map(Some)
            .map_err(|e| format!("cannot open {}: {e}", path.display()).into()),
    };
    let mut storage = match &options.automation {
        Some(path) => rules(path)?,
        None if options.web && (options.snapshot.is_none() || partial) && options.replay.is_none() => {
            if options.snapshot.is_none() || !options.snapshot_scope.includes_rules() {
                session.lua.set_app_data(edit_automation::DefaultFile);
            }
            rules(&options.home.join(edit_automation::FILE))?
        }
        None => None,
    };
    // The merged rules are session-only. Never export them over the profile file.
    let baseline = if partial && options.snapshot_scope.includes_rules() {
        storage.take()
    } else {
        None
    };
    profile_save::register(
        &session,
        &options.home,
        source,
        &options.snapshot_scope,
        baseline.as_ref().and_then(storage::Storage::contents),
    )?;
    if let Some((_, original)) = rewind {
        if storage.as_ref().and_then(storage::Storage::contents) != original.and_then(storage::Storage::contents) {
            return Err("automation file changed during playback".into());
        }
    }
    if let Some(old) = previous {
        // Build in isolation. A bad replacement must not damage live definitions.
        profile_save::restore_settings(&session, old.profile.config.borrow().snapshot())?;
        session.profile.automation.borrow_mut().paused = old.profile.automation.borrow().paused;
        let saved = old.profile.automation.borrow().export_named()?;
        session
            .profile
            .automation
            .borrow_mut()
            .import_named(&session.lua, &saved)?;
        if old.profile.automation.borrow().named_change() {
            session.profile.automation.borrow_mut().keep_named_change();
        }
        let mut map = old.profile.map.borrow().clone();
        map.menu = Default::default();
        map.views.clear();
        *session.profile.map.borrow_mut() = map;
        let old_windows = old.profile.windows.borrow();
        let mut windows = session.profile.windows.borrow_mut();
        windows.main_grid = old_windows.main_grid;
        windows.main_window_size = old_windows.main_window_size;
        if !old_windows.wrap_fixed && !windows.wrap_fixed {
            windows.main.buffer.wrap_at = old_windows.main.buffer.wrap_at;
        }
    } else if let Some(bytes) = storage.as_ref().and_then(storage::Storage::contents) {
        session
            .profile
            .automation
            .borrow_mut()
            .import_named(&session.lua, bytes)
            .map_err(|e| format!("cannot restore automation: {e}"))?;
    }
    if previous.is_none() {
        // Before reading it, so that a save by another session meanwhile is unknown.
        mud_core::map::file::know_autosave(&mut session.profile.map.borrow_mut());
    }
    if let Some(path) = options.map.as_ref().filter(|_| previous.is_none()) {
        load_startup_map(&session, path, options.room)?;
    } else if previous.is_none() && options.replay.is_none() && rewind.is_none() {
        restore_profile_map(&session, &options.home);
    }
    let autosave = match previous {
        Some(old) => old.map_autosave_enabled(),
        None => options.map.is_none() && options.replay.is_none() && rewind.is_none(),
    };
    if autosave {
        session.enable_map_autosave();
    }
    configure_transcript(&session, options)?;
    {
        let mut state = session.profile.automation.borrow_mut();
        state.server = (options.host.clone(), options.port);
        if !state.connected {
            state.transport = options.expected_transport();
        }
        state.wire.startup_connect = previous.is_none() && rewind.is_none() && options.replay.is_none();
    }
    // Give headless percentage layouts a stable virtual canvas.
    session
        .profile
        .windows
        .borrow_mut()
        .main_window_size
        .get_or_insert((1024, 768));
    let scripts = script_io::ScriptIo::with_launcher(&session, relay.clone())?;
    if options.allow_spawn {
        scripts.allow_spawn();
    }
    if let Some(endpoint) = options.mmcp {
        session.lua.set_app_data(endpoint);
    }
    if options.irc {
        scripts.allow_irc();
    }
    let mut downloads = downloads::Downloads::new(&session, &options.home, options.source.clone())?;
    let art = art::Art::new(&options.home);
    if options.replay.is_none() && rewind.is_none() {
        variables::register(&session, &options.home, previous);
    }
    if options.safe {
        package_manager::load(&session, options, &mut downloads, &art)?;
        if previous.is_none() {
            attempts::notice(&session, SAFE_START);
        }
    } else {
        let modules = module_list::resolve(options, previous.is_none() && rewind.is_none())?;
        modules.before.install(&scripts.modules, &session.lua)?;
        package_manager::load(&session, options, &mut downloads, &art)?;
        modules.after.install(&scripts.modules, &session.lua)?;
    }
    mud_lua::automation::run_saved_scripts(&session.lua, &session.profile.automation);
    if let Some(path) = options.script.as_ref().filter(|_| !options.safe) {
        let source = startup_script::read(path, env::var_os("MUD_SCRIPT_REVISION").as_deref())?;
        // Only the offline harness gets a virtual pointer and notification queue.
        // Compare the actual bytes about to run, not the name of a startup file.
        if !options.web
            && env::var("MIST_SPEC_WINDOW").as_deref() == Ok("virtual")
            && source == include_bytes!("../../../tools/spec.lua").as_slice()
        {
            attention::register(&session, true)?;
            session.profile.windows.borrow_mut().widgets.layout_docks = Some(spec_window::layout);
        }
        let chunk = session
            .lua
            .load(source)
            .set_name(format!("@{}", path.display()))
            .set_mode(mlua::chunk::ChunkMode::Text);
        mud_lua::automation::with_caller(&session.lua, false, || chunk.exec())?;
    }
    if rewind.is_none()
        && options.replay.is_none()
        && options.map.is_none()
        && options.snapshot.is_none()
        && !options.safe
        && health::tsunami(&options.host)
    {
        let seed = getrandom::u64().map_err(|e| io::Error::other(e.to_string()))?;
        session
            .lua
            .load(include_str!("tsunami_map.lua"))
            .set_name("@mist/tsunami_map.lua")
            .call::<()>((format!("mist-{seed:016x}"), map_tools::tsunami::handler(&session)?))?;
    }
    if previous.is_none() {
        // Resets raise sysLoadEvent(false) after transferring the decoder.
        // A rewind reconstructs the original startup before replaying bytes.
        // Host::loadMapAndConnect starts a new attempt after packages and
        // startup scripts. Only the later sysLoadEvent can call it off.
        {
            let mut state = session.profile.automation.borrow_mut();
            if state.wire.request == Some(mud_lua::automation::wire::ConnectionRequest::Disconnect) {
                state.wire.request = None;
                controls.borrow_mut().cancel_switch();
            }
        }
        session.profile_loaded(true);
    }
    if previous.is_none() && rewind.is_none() {
        let _ = checkpoint(&session, &mut storage, false);
    }
    let recording = playback.borrow_mut().take();
    if previous.is_some() && (recording.is_some() || controls.borrow().closing() || controls.borrow().switching()) {
        return Err("profile reset cannot switch connections, close or start a replay".into());
    }
    Ok(Startup {
        session,
        storage,
        scripts,
        downloads,
        art,
        recording,
    })
}

async fn run() -> Result<()> {
    let args: Vec<_> = env::args_os().skip(1).collect();
    if args.first().is_some_and(|a| a == "--mcp-pair") {
        return mcp::tailnet::pair(&args[1..]).map_err(|e| e.to_string().into());
    }
    if args.first().is_some_and(|a| a == "--mcp-bridge") {
        let (peer, port) = match args.as_slice() {
            [_] => (None, None),
            [_, flag, ip] if flag == "--tailscale" => (Some(ip.to_str().ok_or("Invalid peer")?), None),
            [_, flag, port] if flag == "--port" => {
                let port = port.to_str().and_then(|p| p.parse().ok()).filter(|p| *p != 0);
                (None, Some(port.ok_or("Invalid MCP port")?))
            }
            _ => return Err("Expected --mcp-bridge [--port PORT | --tailscale IP]".into()),
        };
        return mcp::bridge(peer, port).await.map_err(|e| e.to_string().into());
    }
    if args.first().is_some_and(|arg| arg == "--mcp-launch") {
        return mcp::tailnet::launch(&args[1..]).map_err(|e| e.to_string().into());
    }
    if args.first().is_some_and(|arg| arg == "--inspect-map") {
        return inspect_map::run(&args[1..]);
    }
    if args.first().is_some_and(|arg| arg == "--edit-automation") {
        return edit_automation::manage(&args[1..]);
    }
    #[cfg(not(target_os = "emscripten"))]
    if args
        .first()
        .is_some_and(|arg| arg == "--trusted-certificates" || arg == "--forget-certificate")
    {
        return certificates::manage(&args);
    }
    if args.first().is_some_and(|arg| arg == "--startup-packages") {
        return package_list::manage(&args[1..]);
    }
    if args.first().is_some_and(|arg| arg == "--asset") {
        return maintain_asset(&args[1..]);
    }
    if let [flag, path, action] = args.as_slice() {
        if flag == "--module-list" && action == "--verify-modules" {
            return module_list::verify(Path::new(path));
        }
    }
    if let [flag, path, action, name] = args.as_slice() {
        if flag == "--module-list" && action == "--forget-module" {
            return module_list::forget(Path::new(path), name.to_str().ok_or("invalid module name")?);
        }
        if flag == "--package-list" && action == "--forget-package" {
            return package_list::forget(Path::new(path), name.to_str().ok_or("invalid package name")?);
        }
    }
    if args
        .first()
        .is_some_and(|arg| arg == "--inspect-package" || arg == "--inspect-module")
    {
        let [_, path] = args.as_slice() else {
            return Err(USAGE.into());
        };
        return packages::inspect(Path::new(path), args[0] == "--inspect-module");
    }
    if args.as_slice() == ["--version"] {
        println!("{}", env!("MIST_SOURCE"));
        return Ok(());
    }
    let Some(mut options) = parse(args.into_iter())? else {
        println!("{USAGE}");
        return Ok(());
    };
    if let Some(path) = &mut options.record {
        *path = std::path::absolute(&*path)?;
        for other in [
            &options.history,
            &options.automation,
            &options.package_list,
            &options.module_list,
        ]
        .into_iter()
        .flatten()
        {
            if *path == std::path::absolute(other)? {
                return Err("choose a separate recording file".into());
            }
        }
    }
    if options.replay.is_some() {
        if options.web {
            eprintln!("Keep the replay console URL private.");
        }
    } else if options.web {
        eprintln!("Keep the console URL private. Anyone with it can control this session and save Lua code that runs on your computer.");
        if options.expected_transport() == mud_client::Transport::Telnet {
            eprintln!("Warning: plain TCP is unencrypted. Do not enter passwords.");
        }
    } else {
        if !options.tls && options.ssh.is_none() {
            eprintln!("Warning: plain TCP is unencrypted. Do not enter passwords.");
        }
        #[cfg(any(unix, windows))]
        let editing = terminal::editor::Editor::available();
        #[cfg(not(any(unix, windows)))]
        let editing = false;
        if editing {
            eprintln!("Terminal input is visible until the server requests hidden input.");
        } else {
            eprintln!("Terminal echo is unmanaged. Do not type passwords into the game terminal.");
        }
    }
    #[cfg(not(target_os = "emscripten"))]
    if let Some(proxy) = &mut options.proxy {
        proxy.load_login(&options.name)?;
    }
    #[cfg(not(target_os = "emscripten"))]
    {
        options.loaded_login = auto_login::load(&options);
    }
    let relay = script_io::peers::Relay::new(options.web && options.replay.is_none());
    // Settle every trust question before scripts gain access to stdio.
    transport::prepare(&mut options).await?;
    if let Some(site) = &options.passkey {
        options.ssh_session.connected = Some(attempts::passkey_connection(&options, site).await?);
    }
    if options.oidc.is_some() {
        options.ssh_session.connected = Some(oidc::connect(&options).await?);
    }
    if options.ssh_session.connected.is_some() || options.ssh_session.early.is_some() {
        // No sign-in question is left, so the desktop window can appear while
        // the profile and its packages load.
        if let Some(key) = desktop_key() {
            eprintln!("MudReady: {key}");
        }
    }
    run_after_authentication(options, relay).await
}

// The desktop window accepts private requests only with this session's key.
fn desktop_key() -> Option<String> {
    std::env::var("MUD_DESKTOP_RESIZE_KEY")
        .ok()
        .filter(|key| key.len() == 64 && key.bytes().all(|b| b.is_ascii_hexdigit()))
}

async fn run_after_authentication(options: Options, relay: script_io::peers::Relay) -> Result<()> {
    let Startup {
        mut session,
        mut storage,
        scripts,
        downloads,
        art,
        recording,
    } = prepare(&options, &relay, None)?;
    let controls = destinations::control(&session);
    let result = if controls.borrow().closing() {
        Ok(())
    } else if let Some(recording) = recording {
        controls.borrow_mut().replay();
        if options.record.is_some() {
            return Err("cannot record a replay".into());
        }
        let input = if options.web {
            let home = session
                .lua
                .app_data_ref::<ProfileHome>()
                .expect("profile home")
                .0
                .clone();
            Input::Web(bridge::start(art, options.no_browser, home, options.interrupt.clone()).await?)
        } else {
            Input::Terminal(mpsc::channel(1).1)
        };
        replay::play(
            &mut session,
            recording,
            &options,
            input,
            downloads,
            scripts,
            storage.as_ref(),
        )
        .await
    } else {
        run_live(options, relay, &mut session, &mut storage, scripts, downloads, art).await
    };
    session.profile_exiting();
    variables::save(&session);
    preferences::flush(&session);
    screen::drain_lua_errors(&session);
    checkpoint(&session, &mut storage, true)?;
    result
}

async fn run_live(
    mut options: Options,
    relay: script_io::peers::Relay,
    session: &mut Session,
    storage: &mut Option<storage::Storage>,
    mut scripts: script_io::ScriptIo,
    mut downloads: downloads::Downloads,
    art: art::Art,
) -> Result<()> {
    // Without this, what the game offers is ignored.
    if !options.safe {
        offers::attach(session, &options.home, options.web, options.proxy.is_some());
    }
    let mut controls = destinations::control(session);
    let cancelled = session.profile.automation.borrow().wire.request
        == Some(mud_lua::automation::wire::ConnectionRequest::Disconnect);
    let mut console = attempts::Console {
        input: None,
        art: Some(art),
        used: 0,
        delays: attempts::first_waits(options.reconnect),
        later: attempts::LATER,
    };
    if cancelled {
        options.ssh_session.early = None;
        let preconnected = options.ssh_session.connected.take().is_some();
        if !console.open(session, &options, true).await? {
            return Ok(());
        }
        let redial = match startup_idle::Redial::of(&options) {
            startup_idle::Redial::Any if preconnected => startup_idle::Redial::No,
            redial => redial,
        };
        attempts::idle_notice(session, console.input.as_ref(), redial != startup_idle::Redial::No);
        startup_idle::cancel_pending(session);
        if startup_idle::wait(
            session,
            console.input.as_mut().unwrap(),
            &mut downloads,
            &mut scripts,
            redial,
            None,
        )
        .await?
            == startup_idle::Wake::Close
        {
            return Ok(());
        }
    }
    if controls.borrow().switching() && options.passkey.is_some() {
        return Err("Passkey connections cannot switch destinations".into());
    }
    if controls.borrow().switching() && options.oidc.is_some() {
        return Err("Browser sign-in cannot switch destinations".into());
    }
    let mut recorder = capture::Capture::new(&options.home, options.record.as_deref())?;
    let mut recording_number = 0;
    let mut login = auto_login::AutoLogin::new(&options);
    #[cfg(not(target_os = "emscripten"))]
    let mut page_login: Option<page_login::PageLogin> = None;
    #[cfg(target_os = "emscripten")]
    let mut page_login = Some(page_login::PageLogin::new(Box::new(web::login)));
    let mut start = attempts::Start::Initial;
    loop {
        let (mut socket, transport) = match options.ssh_session.connected.take() {
            Some(connection) => {
                offers::peer(session, options.ssh_session.peer.get());
                connection
            }
            None => {
                let Some(connection) = console
                    .dial(session, &mut options, &mut downloads, &mut scripts, start)
                    .await?
                else {
                    return Ok(());
                };
                connection
            }
        };
        options.accept_new = false;
        // Open normal input only after any interactive SSH prompts finish.
        console.open(session, &options, false).await?;
        let mut rx = console.input.take().expect("live input");
        if start != attempts::Start::Initial {
            recording_number += 1;
            recorder.reconnect(recording_number);
        }
        let connected_at = Instant::now();
        recorder.connected();
        offers::connected(session);
        session.connect_with_transport(&options.host, options.port, transport);
        attention::returned(session);
        if let Some(text) = health::opened(session, &options.host, options.subsystem.as_deref(), transport) {
            attempts::notice(session, &text);
        }
        if let Some(login) = &mut login {
            login.connected(session, &options, connected_at);
        }
        if let Some(form) = &mut page_login {
            form.connected(session);
        }
        // Keep the same pairing and permissions across a Lua VM reload only.
        let mut mcp = mcp::Server::start(session).await;
        let result = 'drive: loop {
            let presence = discord::start(session, connected_at);
            let result = drive(
                session,
                &mut *socket,
                &mut rx,
                &mut downloads,
                &mut scripts,
                storage,
                (&mut recorder, &mut mcp, &mut login, &mut page_login),
            )
            .await;
            if let Some(task) = presence {
                task.abort();
            }
            package_manager::clear_review(session);
            let offered = matches!(result, Ok(End::OfferReset));
            let change = match result {
                Ok(End::PackageReset(reply, view)) => Some((reply, view)),
                Ok(End::Reset | End::OfferReset) => None,
                other => break other,
            };
            let mut next = match prepare(&options, &relay, Some(session)) {
                Ok(profile) => profile,
                Err(error) => {
                    if offered {
                        package_manager::rollback(session);
                        offers::failed(session, &error.to_string());
                    }
                    if let Some((reply, _)) = change {
                        package_manager::rollback(session);
                        let _ = reply.send(Err(format!("Package reload failed. {error}")));
                    }
                    session
                        .profile
                        .automation
                        .borrow_mut()
                        .errors
                        .push(format!("Profile reset failed: {error}"));
                    continue;
                }
            };
            if let Input::Web(ui) = &mut rx {
                *ui.art.lock().unwrap() = std::sync::Arc::new(next.art);
                ui.generation += 1;
                if ui.after_reload() {
                    break 'drive Ok(End::Input);
                }
            }
            // A sysLoadEvent handler must not queue another reset while this
            // one is still dispatching.
            let next_control = destinations::control(&next.session);
            next_control.borrow_mut().begin_reset();
            offers::carry(session, &next.session);
            next.session.resume_connection(session);
            next_control.borrow_mut().take_reset();
            *session = next.session;
            controls = next_control;
            scripts = next.scripts;
            downloads = next.downloads;
            if let Some((reply, mut view)) = change {
                package_manager::refresh(session, &mut view);
                let _ = reply.send(Ok(view));
            }
            if offered {
                offers::installed(session);
            }
            // Keep the original storage guard. A concurrent writer must still
            // be detected on the next checkpoint.
        };
        let unreadable = matches!(&result, Ok(End::Dropped(error)) if error.kind() == io::ErrorKind::InvalidData);
        console.finished_connection(connected_at.elapsed(), unreadable);
        attention::ended(
            session,
            matches!(&result, Ok(End::Closed | End::Left | End::Dropped(_))),
        );
        drop(mcp);
        #[cfg(any(unix, windows))]
        if let Input::Interactive(tty) = &mut rx {
            tty.disconnect()?;
        }
        let _ = timeout(Duration::from_secs(2), socket.shutdown()).await;
        drop(socket);
        // A handler for a dropped stream can call off automatic redial.
        let dropped = matches!(&result, Ok(End::Closed | End::Left | End::Dropped(_) | End::Reconnect));
        session.profile.automation.borrow_mut().wire.startup_connect = dropped && !options.signs_in_with_browser();
        if let Some(login) = &mut login {
            login.disconnected(session, Instant::now());
        }
        if let Some(form) = &mut page_login {
            form.disconnected();
        }
        session.disconnect();
        recorder.disconnect();
        session.lua.set_app_data(recorder.view());
        sharing::disconnect(session);
        variables::save(session);
        preferences::flush(session);
        let _ = checkpoint(session, storage, true);
        display(session, &rx)?;
        if let Input::Web(ui) = &rx {
            screen::publish(
                ui,
                &mut links::Links::default(),
                session,
                &walking::Walk::default(),
                &serde_json::Value::Null,
            );
        }
        let end = result?;
        if controls.borrow().closing() {
            return Ok(());
        }
        use mud_lua::automation::wire::ConnectionRequest;
        let request = session.profile.automation.borrow_mut().wire.request.take();
        if request == Some(ConnectionRequest::Disconnect) {
            controls.borrow_mut().cancel_switch();
            console.input = Some(rx);
            if console.interactive(&options) {
                start = attempts::Start::Idle;
                continue;
            }
            return match end {
                End::Dropped(error) => Err(error.into()),
                _ => Ok(()),
            };
        }
        let switching = controls.borrow().switching() || request == Some(ConnectionRequest::Reconnect);
        // A player who quits the game in a window wants to stay out.
        let retry = options.reconnect && !(options.web && matches!(end, End::Left));
        let redial = !options.signs_in_with_browser() && (switching || retry || matches!(end, End::Reconnect));
        let finished = rx.is_closed() || matches!(end, End::Input);
        if !redial && !finished && options.web {
            // Keep the window, so the server's last text can still be read.
            controls.borrow_mut().cancel_switch();
            if let End::Dropped(error) = end {
                attempts::notice(session, &format!("Connection lost: {error}\n"));
            }
            console.input = Some(rx);
            start = attempts::Start::Idle;
            continue;
        }
        if !redial || finished {
            return match end {
                End::Dropped(error) => Err(error.into()),
                _ => Ok(()),
            };
        }
        console.input = Some(rx);
        if let End::Dropped(error) = end {
            if console.interactive(&options) {
                attempts::notice(session, &format!("Connection lost: {error}\n"));
            } else {
                eprintln!("Connection lost: {error}");
            }
        }
        start = attempts::Start::Retry;
    }
}

#[cfg(target_os = "emscripten")]
fn main() -> ExitCode {
    match web::start(run()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("mist-client: {error}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(not(target_os = "emscripten"))]
#[tokio::main(flavor = "current_thread")]
async fn main() -> ExitCode {
    #[cfg(windows)]
    if std::env::args_os().skip(1).eq([OsString::from(browser::HELPER)]) {
        return browser::dispatch(browser::valid_target);
    }
    #[cfg(windows)]
    if std::env::args_os().skip(1).eq([OsString::from(browser::PAGE)]) {
        return browser::dispatch(browser::valid_page);
    }
    #[cfg(windows)]
    power::full_speed();
    // Scripts can open files. This keeps them from /proc/self/mem, which holds a saved password and
    // the code of the client itself. It also stops core dumps.
    #[cfg(any(target_os = "linux", target_os = "android"))]
    let _ = rustix::process::set_dumpable_behavior(rustix::process::DumpableBehavior::NotDumpable);
    #[cfg(target_os = "android")]
    if std::env::args_os().nth(1).is_some_and(|arg| arg == app_update::SWITCH) {
        // Its downloads wait, which this runtime's own thread must not.
        let update = std::thread::spawn(|| {
            let args: Vec<_> = std::env::args_os().skip(2).collect();
            app_update::run(&args, io::stdout()).map_err(|error| error.to_string())
        });
        return match update.join() {
            Ok(Ok(())) => ExitCode::SUCCESS,
            Ok(Err(error)) => {
                eprintln!("{error}");
                ExitCode::FAILURE
            }
            Err(_) => ExitCode::FAILURE,
        };
    }
    match run().await {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("mist-client: {error}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn screens_come_quickly_at_first_and_slower_in_a_stream() {
        let ms = Duration::from_millis;
        let mut pause = ms(80);
        let stream = [500, 0, 5, 0, 0, 79, 80].map(|quiet| {
            pause = frame_pause(pause, ms(quiet), ms(1));
            pause.as_millis()
        });
        assert_eq!(stream, [2, 8, 16, 32, 64, 80, 2]);
        // A screen that takes long to make leaves time for the game.
        let costly = [1, 5, 10, 500].map(|cost| frame_pause(ms(2), ms(1), ms(cost)).as_millis());
        assert_eq!(costly, [8, 40, 80, 80]);
    }

    #[test]
    fn text_that_is_there_is_read_before_the_screen() {
        let mut text = Unshown::default();
        assert!(!text.wait(), "a screen without new text");
        text.read();
        (0..2).for_each(|_| text.nothing_more());
        assert!(text.wait());
        text.read();
        (0..2).for_each(|_| text.nothing_more());
        assert!(text.wait(), "more came");
        text.nothing_more();
        assert!(!text.wait(), "nothing more came");
        text.read();
        std::thread::sleep(Unshown::MOST);
        text.read();
        assert!(!text.wait(), "a stream holds up the screen");
    }

    #[test]
    fn the_end_of_a_burst_is_shown_at_once() {
        let read = |text: &mut Unshown, bytes| {
            text.received(bytes);
            text.read();
        };
        let look = |text: &mut Unshown| (0..3).for_each(|_| text.nothing_more());
        let mut text = Unshown::default();
        (0..8).for_each(|_| read(&mut text, 8192));
        text.shown();
        assert!(text.bursting() && !text.in_burst(), "all of it so far is on the screen");
        read(&mut text, 100);
        assert!(text.in_burst() && !text.burst_ended(), "more may be there");
        look(&mut text);
        assert!(text.burst_ended());
        text.shown();
        assert!(!text.bursting());
        read(&mut text, 100);
        look(&mut text);
        assert!(!text.burst_ended(), "once for each burst");
        // Lines that come one by one, and large reads far apart.
        for bytes in [100, 8192].repeat(2000) {
            read(&mut text, bytes);
            look(&mut text);
            assert!(!text.in_burst());
        }
    }

    #[test]
    fn a_dropped_connection_is_told_in_plain_words() {
        let tls = "peer closed connection without sending TLS close_notify: https://docs.rs/rustls";
        let End::Dropped(shown) = lost(io::Error::new(io::ErrorKind::UnexpectedEof, tls)) else {
            panic!("the connection should be offered again");
        };
        assert_eq!(shown.kind(), io::ErrorKind::UnexpectedEof);
        assert!(!shown.to_string().contains("http"), "{shown}");
    }

    fn options(args: &[&str]) -> Result<Option<Options>> {
        parse(args.iter().map(OsString::from))
    }

    #[test]
    fn a_saved_login_is_only_for_direct_connections() {
        for other in [
            &["game.example", "22", "--ssh", "pilot"][..],
            &["tsunami.thebigwave.net", "8023", "--tls", "--tsunami-passkey"],
            &["game.example", "23", "--tls", "--passkey", "https://sign.example/"],
        ] {
            let args: Vec<_> = other.iter().copied().chain(["--saved-login"]).collect();
            let error = options(&args).err().unwrap().to_string();
            assert!(error.contains("direct TLS and Telnet"), "{error}");
        }
        assert_eq!(
            options(&["game.example", "23", "--saved-login"]).is_ok(),
            saved_login::SUPPORTED
        );
        assert!(options(&["game.example", "23", "--web", "--piped-login"]).is_ok());
        assert!(options(&["game.example", "23", "--piped-login"]).is_err());
        assert!(options(&["game.example", "22", "--web", "--ssh", "pilot", "--piped-login"]).is_err());
    }

    #[test]
    fn a_passkey_site_needs_a_secure_direct_game() {
        let site = "https://sign.example/in";
        let with = |start: &[&str], more: &[&str]| {
            let args: Vec<_> = start.iter().chain(&["--passkey", site]).chain(more).copied().collect();
            options(&args).map(|o| o.unwrap())
        };
        let tls = ["game.example", "4000", "--tls"];
        let opts = with(&tls, &["--tls-ca", "ca.pem"]).unwrap();
        assert_eq!(opts.tls_ca(), Some(Path::new("ca.pem")));
        let socket = |opts: Options| opts.passkey.unwrap().socket();
        assert_eq!(socket(opts), "wss://sign.example/in/?host=game.example&port=4000");
        let preset = options(&["tsunami.thebigwave.net", "8023", "--tls", "--tsunami-passkey"]);
        assert_eq!(socket(preset.unwrap().unwrap()), "wss://client.thebigwave.net/");
        for (start, more, reason) in [
            (&["game.example", "4000"][..], &[][..], "--passkey requires --tls"),
            (
                &["game.example", "22", "--ssh", "pilot"],
                &[],
                "--passkey requires --tls",
            ),
            (&["--replay", "a.dat"], &[], "--passkey requires --tls"),
            (&tls, &["--ssh", "pilot"], "either --tls or --ssh"),
            (&tls, &["--encoding", "latin1"], "UTF-8"),
            (&tls, &["--proxy", "socks5://127.0.0.1:1080"], "Browser sign-in"),
            (&tls, &["--tsunami-passkey"], "choose either --passkey"),
            (&tls, &["--passkey", site], USAGE),
        ] {
            let error = with(start, more).err().unwrap().to_string();
            assert!(error.contains(reason), "{more:?}: {error}");
        }
        let error = options(&[
            "game.example",
            "4000",
            "--tls",
            "--passkey",
            "https://me:hunter2@sign.example/",
        ]);
        let error = error.err().unwrap().to_string();
        assert!(
            error.contains("expected a sign-in site") && !error.contains("hunter2"),
            "{error}"
        );
    }

    #[tokio::test]
    async fn safe_start_runs_nothing_and_saves_every_item() {
        for other in [
            &["--replay", "a.dat", "--safe-start"][..],
            &["game.example", "23", "--safe-start", "--snapshot", "a.json"],
        ] {
            let error = options(other).err().unwrap().to_string();
            assert!(error.contains("not a replay or a snapshot"), "{error}");
        }
        let home = tempfile::tempdir().unwrap();
        let file = home.path().join(edit_automation::FILE);
        let rules = r#"{"version":1,"aliases":[],"timers":[],"triggers":[],"scripts":[
            {"name":"on","source":"ran = true","enabled":true,"parent":null,"data":null},
            {"name":"off","source":"ran = true","enabled":false,"parent":null,"data":null}]}"#;
        fs::write(&file, rules).unwrap();
        let mut opts = options(&[
            "127.0.0.1",
            "23",
            "--web",
            "--safe-start",
            "--script",
            "missing.lua",
            "--module",
            "missing.xml",
        ])
        .unwrap()
        .unwrap();
        opts.home = home.path().to_owned();
        let relay = script_io::peers::Relay::new(false);
        let mut first = prepare(&opts, &relay, None).unwrap();
        // A reload is still a safe one, and saves what it was given.
        let next = prepare(&opts, &relay, Some(&first.session)).unwrap();
        for start in [&first, &next] {
            assert!(start.session.profile.automation.borrow().halted());
            assert!(!start.session.lua.globals().get::<bool>("ran").unwrap());
        }
        next.session.lua.load("permAlias('new','','^n$','')").exec().unwrap();
        checkpoint(&next.session, &mut first.storage, true).unwrap();
        let saved: serde_json::Value = serde_json::from_slice(&fs::read(&file).unwrap()).unwrap();
        assert_eq!(saved["aliases"].as_array().unwrap().len(), 1);
        let before: serde_json::Value = serde_json::from_str(rules).unwrap();
        assert_eq!(saved["scripts"], before["scripts"]);
    }

    #[tokio::test]
    async fn overlay_resets_with_map_menus() {
        let home = tempfile::tempdir().unwrap();
        let mut opts = options(&["127.0.0.1", "23"]).unwrap().unwrap();
        opts.home = home.path().to_owned();
        let relay = script_io::peers::Relay::new(false);
        let first = prepare(&opts, &relay, None).unwrap();
        first
            .session
            .lua
            .load("addRoom(1) assert(addMapMarker('m',1)) assert(addMapPath('p',{1}))")
            .exec()
            .unwrap();
        let next = prepare(&opts, &relay, Some(&first.session)).unwrap();
        let map = next.session.profile.map.borrow();
        assert!(map.rooms.room(1).is_some());
        assert!(map.menu.overlay.markers.is_empty() && map.menu.overlay.paths.is_empty());
    }

    #[tokio::test]
    async fn cancelled_profile_stays_idle_until_a_fresh_request_or_close() {
        for redial in [
            startup_idle::Redial::No,
            startup_idle::Redial::Player,
            startup_idle::Redial::Any,
        ] {
            let scripted = redial == startup_idle::Redial::Any;
            let home = tempfile::tempdir().unwrap();
            let mut opts = options(&["127.0.0.1", "23"]).unwrap().unwrap();
            opts.home = home.path().to_owned();
            let script = opts.home.join("idle.lua");
            fs::write(
                &script,
                r#"
                registerAnonymousEventHandler("sysLoadEvent",function()
                    assert(connectToServer("127.0.0.1", 24))
                    disconnect()
                    tempTimer(0.02,function()
                        fired = true
                        reconnect()
                        tempTimer(0.1,function() closed = true; closeProfile() end)
                    end)
                end)
            "#,
            )
            .unwrap();
            opts.script = Some(script);
            let relay = script_io::peers::Relay::new(false);
            let mut game = prepare(&opts, &relay, None).unwrap();
            let (tx, rx) = mpsc::channel(4);
            tx.send(Ok("discarded".to_owned())).await.unwrap();
            let mut input = Input::Terminal(rx);
            startup_idle::cancel_pending(&game.session);
            let ready = timeout(
                Duration::from_secs(3),
                startup_idle::wait(
                    &mut game.session,
                    &mut input,
                    &mut game.downloads,
                    &mut game.scripts,
                    redial,
                    None,
                ),
            )
            .await
            .unwrap()
            .unwrap();
            assert_eq!(ready == startup_idle::Wake::Script, scripted);
            assert!(!destinations::control(&game.session).borrow().switching());
            assert!(game.session.take_output().is_empty());
            assert!(!game.session.profile.automation.borrow().connected);
            game.session.lua.load("assert(fired)").exec().unwrap();
            assert_eq!(game.session.lua.globals().get::<bool>("closed").unwrap(), !scripted);
        }
    }

    #[tokio::test]
    async fn offers_learn_the_address_of_a_connection_made_before_the_scripts() {
        let home = tempfile::tempdir().unwrap();
        let mut opts = options(&["127.0.0.1", "4000"]).unwrap().unwrap();
        opts.home = home.path().to_owned();
        let relay = script_io::peers::Relay::new(false);
        let mut game = prepare(&opts, &relay, None).unwrap();
        offers::attach(&game.session, &opts.home, false, false);
        let ip = "192.168.7.7".parse().unwrap();
        let (stream, _game) = tokio::io::duplex(64);
        opts.ssh_session.early = Some(Ok(Ok((Box::new(stream), mud_client::Transport::Tls))));
        opts.ssh_session.peer.set(Some(ip));
        let (_tx, rx) = mpsc::channel(4);
        let mut console = attempts::Console {
            input: Some(Input::Terminal(rx)),
            art: None,
            used: 0,
            delays: [0; 3],
            later: &[],
        };
        let start = crate::attempts::Start::Initial;
        let dial = console.dial(
            &mut game.session,
            &mut opts,
            &mut game.downloads,
            &mut game.scripts,
            start,
        );
        assert!(timeout(Duration::from_secs(3), dial).await.unwrap().unwrap().is_some());
        assert_eq!(offers::known_peer(&game.session), Some(ip));
    }

    #[tokio::test]
    async fn refused_attempt_can_be_cancelled_during_backoff() {
        let reserved = tokio::net::TcpSocket::new_v4().unwrap();
        reserved.bind("127.0.0.1:0".parse().unwrap()).unwrap();
        let port = reserved.local_addr().unwrap().port().to_string();
        let home = tempfile::tempdir().unwrap();
        let mut opts = options(&["127.0.0.1", &port]).unwrap().unwrap();
        opts.home = home.path().to_owned();
        let relay = script_io::peers::Relay::new(false);
        let mut game = prepare(&opts, &relay, None).unwrap();
        game.session
            .lua
            .load(
                r#"
            failures=0
            registerAnonymousEventHandler("sysDisconnectionEvent",function()
                failures=failures+1
                reconnect()
                tempTimer(0.02,function() stopped=true; disconnect() end)
            end)
        "#,
            )
            .exec()
            .unwrap();
        let (_tx, rx) = mpsc::channel(4);
        let mut console = attempts::Console {
            input: Some(Input::Terminal(rx)),
            art: None,
            used: 0,
            delays: [0, 30, 30],
            later: &[],
        };
        let attempt = console.dial(
            &mut game.session,
            &mut opts,
            &mut game.downloads,
            &mut game.scripts,
            crate::attempts::Start::Retry,
        );
        assert!(timeout(Duration::from_secs(3), attempt)
            .await
            .unwrap()
            .unwrap()
            .is_none());
        game.session.lua.load("assert(failures==1 and stopped)").exec().unwrap();
    }

    #[tokio::test]
    async fn refused_retries_get_fresh_slots_after_stable_connections() {
        let reserved = tokio::net::TcpSocket::new_v4().unwrap();
        reserved.bind("127.0.0.1:0".parse().unwrap()).unwrap();
        let port = reserved.local_addr().unwrap().port();
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let target = listener.local_addr().unwrap().port();
        let home = tempfile::tempdir().unwrap();
        let mut opts = options(&["127.0.0.1", &port.to_string()]).unwrap().unwrap();
        opts.home = home.path().to_owned();
        let relay = script_io::peers::Relay::new(false);
        let mut game = prepare(&opts, &relay, None).unwrap();
        let s = &mut game.session;
        s.lua.globals().set("target", target).unwrap();
        s.lua
            .load(
                r#"
            failures=0
            registerAnonymousEventHandler("sysDisconnectionEvent",function()
                if lost then lost=false; return end
                failures=failures+1
                if failures%2==0 then assert(connectToServer("127.0.0.1",target)) end
            end)
        "#,
            )
            .exec()
            .unwrap();
        let (_tx, rx) = mpsc::channel(4);
        let mut console = attempts::Console {
            input: Some(Input::Terminal(rx)),
            art: None,
            used: 0,
            delays: [0; 3],
            later: &[],
        };
        for n in 1..=2 {
            opts.port = port;
            let dial = console.dial(
                s,
                &mut opts,
                &mut game.downloads,
                &mut game.scripts,
                crate::attempts::Start::Retry,
            );
            let _stream = timeout(Duration::from_secs(20), dial).await.unwrap().unwrap().unwrap();
            assert_eq!(opts.port, target);
            let _accepted = timeout(Duration::from_secs(2), listener.accept())
                .await
                .unwrap()
                .unwrap();
            s.connect_with_transport("127.0.0.1", target, mud_client::Transport::Telnet);
            assert_eq!(s.lua.globals().get::<i32>("failures").unwrap(), n * 2);
            s.lua.globals().set("lost", true).unwrap();
            console.finished_connection(Duration::from_millis(4999), false);
            assert_eq!(console.used, 3);
            console.finished_connection(Duration::from_secs(5), false);
            assert_eq!(console.used, 0);
            s.disconnect();
        }
    }

    #[tokio::test]
    async fn refused_retries_follow_the_last_handler_request_within_the_budget() {
        let reserved = tokio::net::TcpSocket::new_v4().unwrap();
        reserved.bind("127.0.0.1:0".parse().unwrap()).unwrap();
        let port = reserved.local_addr().unwrap().port().to_string();
        let server = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let target = server.local_addr().unwrap().port();
        for (code, expected, connected) in [
            ("disconnect()", 1, false),
            ("closeProfile()", 1, false),
            ("assert(connectToServer('127.0.0.1',target)); disconnect()", 1, false),
            (
                "if n==2 then disconnect(); assert(connectToServer('127.0.0.1',target)) end",
                2,
                true,
            ),
            (
                r#"if n==3 then
                local ok,reason=connectToServer('127.0.0.1',target)
                assert(not ok and reason:find('exhausted'))
                assert(not reconnect())
                exhausted=true
            end"#,
                3,
                false,
            ),
        ] {
            let home = tempfile::tempdir().unwrap();
            let mut opts = options(&["127.0.0.1", &port]).unwrap().unwrap();
            opts.home = home.path().to_owned();
            let relay = script_io::peers::Relay::new(false);
            let mut game = prepare(&opts, &relay, None).unwrap();
            let s = &mut game.session;
            s.profile.automation.borrow_mut().wire.startup_connect = false;
            s.lua.globals().set("target", target).unwrap();
            s.lua
                .load(format!(
                    r#"
                n=0
                registerAnonymousEventHandler('sysDisconnectionEvent',function()
                    n=n+1
                    {code}
                end)
            "#
                ))
                .exec()
                .unwrap();
            let (_tx, rx) = mpsc::channel(4);
            let mut console = attempts::Console {
                input: Some(Input::Terminal(rx)),
                art: None,
                used: 0,
                delays: [0, 0, 0],
                later: &[],
            };
            let result = timeout(
                Duration::from_secs(20),
                console.dial(
                    s,
                    &mut opts,
                    &mut game.downloads,
                    &mut game.scripts,
                    crate::attempts::Start::Retry,
                ),
            )
            .await
            .unwrap();
            if expected == 3 {
                assert!(result.is_err());
                assert!(s.lua.globals().get::<bool>("exhausted").unwrap());
            } else {
                assert_eq!(result.unwrap().is_some(), connected);
            }
            assert_eq!(s.lua.globals().get::<i32>("n").unwrap(), expected, "{code}");
            assert!(!destinations::control(s).borrow().switching());
            assert_eq!(opts.port == target, connected);
        }
    }

    #[tokio::test]
    async fn refused_dials_report_once_and_cancelled_dials_stay_silent() {
        // Reserve a local port without listening, so a refusal cannot race a new server.
        let socket = tokio::net::TcpSocket::new_v4().unwrap();
        socket.bind("127.0.0.1:0".parse().unwrap()).unwrap();
        let port = socket.local_addr().unwrap().port().to_string();
        for cancelled in [false, true] {
            let home = tempfile::tempdir().unwrap();
            let mut opts = options(&["127.0.0.1", &port, "--web", "--no-browser"])
                .unwrap()
                .unwrap();
            opts.home = home.path().to_owned();
            let script = opts.home.join("attempt.lua");
            let mut source = String::from(
                r#"
                registerAnonymousEventHandler("sysDisconnectionEvent", function()
                    local f = assert(io.open(getMudletHomeDir().."/events", "a"))
                    f:write(tostring(select(3, getConnectionInfo())), " ",
                        table.concat(getLines("main", 0, getLastLineNumber("main")+1), ""), "\n")
                    f:close()
                end)
                registerAnonymousEventHandler("sysLoadEvent", function()
                    disconnect()
                    disconnect()
            "#,
            );
            if !cancelled {
                source.push_str("reconnect()");
            } else {
                source.push_str("tempTimer(0.02, function() closeProfile() end)");
            }
            source.push_str(" end)");
            fs::write(&script, source).unwrap();
            opts.script = Some(script);
            let relay = script_io::peers::Relay::new(false);
            let result = timeout(Duration::from_secs(5), run_after_authentication(opts, relay))
                .await
                .unwrap();
            assert_eq!(result.is_ok(), cancelled);
            let events = home.path().join("events");
            if cancelled {
                assert!(!events.exists());
            } else {
                assert_eq!(fs::read_to_string(events).unwrap().trim(), "false Unable to connect");
            }
        }
    }

    #[tokio::test]
    async fn startup_cancellation_drops_preconnected_streams_before_live_io() {
        use mud_client::Transport;
        use tokio::io::AsyncReadExt;
        for transport in [Transport::Tls, Transport::SshShell, Transport::SshSubsystem] {
            let home = tempfile::tempdir().unwrap();
            let mut opts = options(&["localhost", "23", "--web", "--no-browser"]).unwrap().unwrap();
            opts.home = home.path().to_owned();
            let script = opts.home.join("cancel.lua");
            fs::write(
                &script,
                r#"
                registerAnonymousEventHandler("sysLoadEvent", function()
                    disconnect()
                    assert(feedTelnet(""))
                    tempTimer(0.02, function()
                        local file = assert(io.open(getMudletHomeDir().."/idle", "w"))
                        file:close()
                        closeProfile()
                    end)
                end)
                "#,
            )
            .unwrap();
            opts.script = Some(script);
            let recording = opts.home.join("live.mist");
            opts.record = Some(recording.clone());
            let (stream, mut peer) = tokio::io::duplex(64);
            opts.ssh_session.connected = Some((Box::new(stream), transport));
            let relay = script_io::peers::Relay::new(false);
            tokio::time::timeout(Duration::from_secs(5), run_after_authentication(opts, relay))
                .await
                .unwrap()
                .unwrap();
            assert!(home.path().join("idle").exists());
            assert_eq!(peer.read(&mut [0; 1]).await.unwrap(), 0);
            assert!(!recording.exists());
        }
    }

    #[tokio::test]
    async fn copied_profile_runs_saved_automation_on_start() {
        let home = tempfile::tempdir().unwrap();
        let mut opts = options(&["localhost", "23", "--web"]).unwrap().unwrap();
        opts.home = home.path().to_owned();
        let rules = serde_json::json!({
            "version": 1, "aliases": [], "triggers": [], "timers": [],
            "scripts": [{"name": "Probe", "enabled": true, "parent": null,
                         "source": "copied_script_ran = true", "data": null}]
        });
        fs::write(opts.home.join(edit_automation::FILE), rules.to_string()).unwrap();
        let relay = script_io::peers::Relay::new(false);
        let first = prepare(&opts, &relay, None).unwrap();
        first
            .session
            .lua
            .load("assert(copied_script_ran == true)")
            .exec()
            .unwrap();
    }

    #[tokio::test]
    async fn package_map_is_restored_before_startup_scripts_and_survives_bad_newer_snapshot() {
        let home = tempfile::tempdir().unwrap();
        let root = home.path();
        let original = Session::new("demo", root).unwrap();
        original
            .lua
            .load(
                r#"
            local area=addAreaName("Cave")
            addRoom(1,area); addRoom(32,area)
            setRoomCoordinates(32,1,0,0); setExit(1,32,"e"); centerview(1)
            setRoomUserData(1,"tsunami.gmcp_id","2483")
            setMapUserData("tsunami.map_id","stable-map-id")
            assert(saveMap())
        "#,
            )
            .exec()
            .unwrap();
        let dir = root.join("map");
        let saved = fs::read_dir(&dir).unwrap().next().unwrap().unwrap().path();
        let bytes = fs::read(&saved).unwrap();
        fs::write(dir.join("9999-12-31#23-59-59map.dat"), b"partial").unwrap();
        let other = Session::new("demo", root).unwrap();
        other
            .lua
            .load("addRoom(9); centerview(9); assert(saveMap('map/map-Zoo.dat'))")
            .exec()
            .unwrap();
        let script = root.join("check.lua");
        fs::write(
            &script,
            r#"
            assert(getMapUserData("tsunami.map_id")=="stable-map-id")
            assert(getRoomUserData(1,"tsunami.gmcp_id")=="2483")
            assert(getRoomExits(1).east==32 and getPlayerRoom()==1)
        "#,
        )
        .unwrap();
        let mut opts = options(&["localhost", "23"]).unwrap().unwrap();
        opts.home = root.to_owned();
        opts.name = "demo".into();
        opts.script = Some(script);
        let relay = script_io::peers::Relay::new(false);
        let first = prepare(&opts, &relay, None).unwrap();
        assert_eq!(first.session.profile.map.borrow().rooms.room_count(), 2);
        assert_eq!(fs::read(&saved).unwrap(), bytes);
        opts.script = None;
        opts.map = Some(dir.join("map-Zoo.dat"));
        assert_eq!(
            prepare(&opts, &relay, None)
                .unwrap()
                .session
                .profile
                .map
                .borrow()
                .player_room,
            Some(9)
        );
        fs::remove_file(saved).unwrap();
        opts.map = None;
        assert_eq!(
            prepare(&opts, &relay, None)
                .unwrap()
                .session
                .profile
                .map
                .borrow()
                .rooms
                .room_count(),
            0
        );
    }

    /// No script saves here. The desktop app stops this process with a kill,
    /// so the map must reach the disk without a clean exit.
    #[tokio::test]
    async fn a_changed_map_is_kept_without_a_script_saving_it() {
        let home = tempfile::tempdir().unwrap();
        let root = home.path();
        let relay = script_io::peers::Relay::new(false);
        let mut opts = options(&["localhost", "23"]).unwrap().unwrap();
        opts.home = root.to_owned();
        opts.name = "demo".into();
        let start = |opts: &Options| prepare(opts, &relay, None).unwrap().session;
        let lua = |session: &Session, code: &str| session.lua.load(code).exec().unwrap();
        let rooms = |session: &Session| session.profile.map.borrow().rooms.room_count();
        let file = root.join("map").join(mud_client::map_autosave::FILE);

        let mut first = start(&opts);
        first.tick();
        first.profile_exiting();
        assert!(!file.exists(), "an empty map needs no file");
        first.connect("localhost", 23);
        lua(&first, "addRoom(1); addRoom(2); centerview(2)");
        assert!(
            first.map_autosave_wait().is_some(),
            "the time starts before the next tick"
        );
        first.tick();
        assert!(!file.exists(), "changes collect first");
        let wait = first.map_autosave_wait().unwrap();
        assert!(wait <= std::time::Duration::from_secs(10), "{wait:?}");
        first.disconnect();
        assert!(file.exists());
        assert_eq!(first.map_autosave_wait(), None);
        drop(first);

        let mut second = start(&opts);
        assert_eq!((rooms(&second), second.profile.map.borrow().player_room), (2, Some(2)));
        lua(
            &second,
            "registerAnonymousEventHandler('sysExitEvent', function() addRoom(3) end)",
        );
        second.profile_exiting();

        // An export never counts, nor does an unreadable autosave.
        let export = root.join("map/map-Zoo.dat");
        fs::copy(&file, &export).unwrap();
        assert_eq!(rooms(&start(&opts)), 3);
        let good = fs::read(&file).unwrap();
        fs::write(&file, b"partial").unwrap();
        let mut unread = start(&opts);
        assert_eq!(rooms(&unread), 0);
        let shown = unread.profile.windows.borrow().terminal_echo.clone().unwrap();
        assert!(shown.contains("could not be read"), "{shown}");
        lua(&unread, "addRoom(7)");
        unread.profile_exiting();
        let kept = root.join("map/autosave-2.dat");
        assert_eq!(fs::read(&kept).unwrap(), b"partial", "a new map must not replace it");
        fs::write(&file, b"partial").unwrap();

        // Two sessions at once: the second one keeps the first one's map.
        let (mut one, mut two) = {
            fs::write(&file, &good).unwrap();
            (start(&opts), start(&opts))
        };
        lua(&one, "addRoom(11)");
        one.profile_exiting();
        let theirs = fs::read(&file).unwrap();
        lua(&two, "addRoom(12)");
        two.profile_exiting();
        two.profile_exiting();
        assert_eq!(fs::read(&file).unwrap(), theirs);
        assert!(root.join("map/autosave-3.dat").exists());
        let shown = two.profile.windows.borrow().terminal_echo.clone().unwrap();
        assert_eq!(shown.matches("Another window").count(), 1, "{shown}");
        fs::write(&file, b"partial").unwrap();

        // The latest of the autosave and the saveMap() snapshots wins, the other is the fallback.
        let snapshot = root.join("map/2026-01-02#03-04-05map.dat");
        let mut smaller = Session::new("demo", root).unwrap();
        lua(
            &smaller,
            "addRoom(9); assert(saveMap('map/2026-01-02#03-04-05map.dat'))",
        );
        smaller.profile_exiting();
        let age = |path: &Path, seconds: u64| {
            let time = std::time::SystemTime::now() - std::time::Duration::from_secs(seconds);
            fs::File::options()
                .write(true)
                .open(path)
                .unwrap()
                .set_modified(time)
                .unwrap();
        };
        age(&file, 10);
        age(&snapshot, 100);
        assert_eq!(rooms(&start(&opts)), 1, "falls back to the snapshot");
        fs::write(&file, &good).unwrap();
        age(&file, 10);
        assert_eq!(rooms(&start(&opts)), 3);
        age(&file, 1000);
        assert_eq!(rooms(&start(&opts)), 1);

        // Neither an explicit map file nor a session reset from one is saved.
        opts.map = Some(export);
        let mut chosen = start(&opts);
        let mut reset = prepare(&opts, &relay, Some(&chosen)).unwrap().session;
        for session in [&mut chosen, &mut reset] {
            lua(session, "addRoom(50)");
            session.profile_exiting();
        }
        assert_eq!(fs::read(&file).unwrap(), good);
        opts.map = None;
        let old = start(&opts);
        let mut reset = prepare(&opts, &relay, Some(&old)).unwrap().session;
        lua(&reset, "addRoom(51)");
        reset.profile_exiting();
        assert_ne!(fs::read(&file).unwrap(), good, "a reset keeps saving");
    }

    #[tokio::test]
    async fn a_map_that_cannot_be_saved_is_reported_once() {
        let home = tempfile::tempdir().unwrap();
        let mut opts = options(&["localhost", "23"]).unwrap().unwrap();
        opts.home = home.path().to_owned();
        let mut session = prepare(&opts, &script_io::peers::Relay::new(false), None)
            .unwrap()
            .session;
        fs::write(home.path().join("map"), b"in the way").unwrap();
        session.lua.load("addRoom(1)").exec().unwrap();
        session.profile_exiting();
        session.profile_exiting();
        let shown = session.profile.windows.borrow().terminal_echo.clone().unwrap();
        assert_eq!(shown.matches("Could not save the map").count(), 1, "{shown}");
        assert!(session.profile.map.borrow().rooms.unsaved);
    }

    fn tsunami_packet(session: &mut Session, text: &str) -> String {
        session
            .receive(&[&b"\xff\xfa\xc9"[..], text.as_bytes(), b"\xff\xf0"].concat())
            .unwrap();
        assert!(
            session.profile.automation.borrow().errors.is_empty(),
            "{:?}",
            session.profile.automation.borrow().errors
        );
        String::from_utf8_lossy(&session.take_output()).into_owned()
    }

    const LIVE_ROOM: &str = r#"room {"id":64,"areaid":"Town","placed":1,"x":-3,"y":0,"z":0,"exit_ids":{"east":65}}"#;

    /// Only drives Session state and in-memory Telnet bytes. No transport,
    /// DNS, credentials, live rooms or user map files are involved.
    #[tokio::test]
    #[ignore = "requires a trusted TsunamiMapper.mpackage in TSUNAMI_PACKAGE_DIR"]
    async fn tsunami_package_walks_across_areas_and_reloads_offline() {
        const CROSSING: &str = r#"room {"id":65,"areaid":"Hills","x":2,"y":0,"z":0,"exit_ids":{"west":64,"north":66}}"#;
        const SUMMIT: &str = r#"room {"id":66,"areaid":"Hills","x":2,"y":1,"z":0,"exit_ids":{"south":65}}"#;
        let home = tempfile::tempdir().unwrap();
        let package = PathBuf::from(env::var_os("TSUNAMI_PACKAGE_DIR").unwrap())
            .join("TsunamiMapper.mpackage")
            .canonicalize()
            .unwrap();
        let opts = options(&[
            "mapper.invalid",
            "23",
            "--home",
            home.path().to_str().unwrap(),
            "--package",
            package.to_str().unwrap(),
        ])
        .unwrap()
        .unwrap();
        let relay = script_io::peers::Relay::new(false);
        let mut game = prepare(&opts, &relay, None).unwrap();
        let session = &mut game.session;
        session
            .lua
            .load("assert(TsunamiMapper and TsunamiMapper.loaded)")
            .exec()
            .unwrap();
        session.connect(&opts.host, opts.port);
        session.receive(b"\xff\xfb\xc9").unwrap();
        assert!(!String::from_utf8_lossy(&session.take_output()).contains("Map.Sync"));
        assert!(tsunami_packet(session, LIVE_ROOM).contains("Map.Sync"));
        for room in [CROSSING, SUMMIT, LIVE_ROOM] {
            assert!(tsunami_packet(session, room).is_empty());
        }
        let check = r#"
            local start = getPlayerRoom()
            local crossing = getRoomExits(start).east
            local summit = getRoomExits(crossing).north
            assert(getRoomArea(start) ~= getRoomArea(crossing))
            assert(getRoomArea(crossing) == getRoomArea(summit))
            assert(getRoomUserData(summit, 'tsunami.gmcp_id') == '66')
            assert(getPath(start, summit) and table.concat(speedWalkDir, ',') == 'e,n')
            return start, crossing, summit
        "#;
        let (start, crossing, summit): (i32, i32, i32) = session.lua.load(check).eval().unwrap();
        let mut walk = walking::Walk::default();
        let now = Instant::now();
        // A rejection followed by the same room must never advance or retry.
        for rejected in [true, false] {
            walk.preview(session, start, summit);
            let preview = walk.snapshot();
            assert_eq!(preview["rooms"], serde_json::json!([start, crossing, summit]));
            walk.start(session, preview["id"].as_u64().unwrap() as u32);
            let wait = walk.tick(session, now).unwrap();
            assert_eq!(session.take_output(), b"e\r\n");
            if rejected {
                session.receive(b"You cannot go that way.\r\n").unwrap();
                assert_eq!(session.profile.map.borrow().player_room, Some(start));
                assert!(tsunami_packet(session, LIVE_ROOM).is_empty());
                assert_eq!(walk.tick(session, now + wait / 2), Some(wait / 2));
                assert!(session.take_output().is_empty());
                assert!(walk.tick(session, now + wait).is_none());
                assert_eq!(walk.snapshot()["status"], "stopped");
                assert_eq!(
                    walk.snapshot()["message"],
                    "Timed out waiting for the mapper to confirm movement."
                );
                assert_eq!(walk.snapshot()["completed"], 0);
                // A late confirmation can move the player, but must never resume a stopped walk.
                assert!(tsunami_packet(session, CROSSING).is_empty());
                assert_eq!(session.profile.map.borrow().player_room, Some(crossing));
                assert!(walk.tick(session, now + wait + wait).is_none());
                assert_eq!(walk.snapshot()["status"], "stopped");
                assert_eq!(walk.snapshot()["completed"], 0);
                assert!(session.take_output().is_empty());
                assert!(tsunami_packet(session, LIVE_ROOM).is_empty());
                assert!(session.take_output().is_empty());
            }
        }
        assert!(tsunami_packet(session, CROSSING).is_empty());
        assert!(walk.tick(session, now).is_some());
        assert_eq!(session.take_output(), b"n\r\n");
        assert!(tsunami_packet(session, SUMMIT).is_empty());
        assert!(walk.tick(session, now).is_none());
        assert_eq!(walk.snapshot()["status"], "arrived");
        assert_eq!(walk.snapshot()["completed"], 2);
        assert!(session.take_output().is_empty());
        assert!(tsunami_packet(session, LIVE_ROOM).is_empty());
        session.lua.load("assert(saveMap())").exec().unwrap();
        drop(game);

        let mut restored = prepare(&opts, &relay, None).unwrap();
        let session = &mut restored.session;
        assert_eq!(
            session.lua.load(check).eval::<(i32, i32, i32)>().unwrap(),
            (start, crossing, summit)
        );
        session.connect(&opts.host, opts.port);
        session.receive(b"\xff\xfb\xc9").unwrap();
        assert!(!String::from_utf8_lossy(&session.take_output()).contains("Map.Sync"));
        assert!(tsunami_packet(session, CROSSING).contains("Map.Sync"));
        let map = session.profile.map.borrow();
        assert_eq!(map.player_room, Some(crossing));
        assert_eq!(map.rooms.room_count(), 3);
    }

    #[tokio::test]
    async fn preset_mapper_syncs_once_and_restores_its_map() {
        let home = tempfile::tempdir().unwrap();
        let mut opts = options(&["tsunami.thebigwave.net", "8023"]).unwrap().unwrap();
        opts.home = home.path().to_owned();
        let relay = script_io::peers::Relay::new(false);
        let mut first = prepare(&opts, &relay, None).unwrap();
        let session = &mut first.session;
        session.connect_with_transport(&opts.host, opts.port, mud_client::Transport::Tls);
        session.receive(b"\xff\xfb\xc9").unwrap();
        assert!(!tsunami_packet(session, r#"char.vitals {"hp":10}"#).contains("Map.Sync"));
        assert!(tsunami_packet(session, LIVE_ROOM).contains("Map.Sync"));
        assert!(!tsunami_packet(session, LIVE_ROOM).contains("Map.Sync"));
        let key: String = session
            .lua
            .load("return getMapUserData('tsunami.map_id')")
            .eval()
            .unwrap();
        assert_eq!(session.profile.map.borrow().rooms.room_count(), 1);
        for packet in [
            r#"Map.Begin {"map":"ID","scope":"character","full":1,"total":2}"#,
            r#"Map.Rooms {"map":"other","rooms":[[91,"Bogus",0,0,0,{},{},[]]]}"#,
            r#"Map.Rooms {"map":"ID","rooms":[[64,"Town",-3,0,0,{"east":65},{},["road"]]]}"#,
            r#"Map.Rooms {"map":"ID","rooms":[[65,"Town",-2,0,0,{"west":64,"north":999},{},["forest"]]]}"#,
            r#"Map.End {"map":"ID","sent":2}"#,
        ] {
            tsunami_packet(session, &packet.replace("ID", &key));
        }
        session.lua.load("assert(getPlayerRoom()==1 and getRoomExits(1).east==2 and getRoomExits(2).west==1 and getRoomEnv(2)==273 and getExitStubs(2)[0]==1)").exec().unwrap();
        session.disconnect();
        session.connect_with_transport(&opts.host, opts.port, mud_client::Transport::Tls);
        session.receive(b"\xff\xfb\xc9").unwrap();
        assert!(tsunami_packet(session, LIVE_ROOM).contains(&key));
        session.connect(&opts.host, opts.port);
        session.receive(b"\xff\xfb\xc9").unwrap();
        assert!(!tsunami_packet(session, LIVE_ROOM).contains("Map.Sync"));
        drop(first);
        let mut again = prepare(&opts, &relay, None).unwrap();
        let session = &mut again.session;
        assert_eq!(session.profile.map.borrow().rooms.room_count(), 2);
        session.connect_with_transport(&opts.host, opts.port, mud_client::Transport::Tls);
        session.receive(b"\xff\xfb\xc9").unwrap();
        assert!(tsunami_packet(session, LIVE_ROOM).contains(&key));
    }

    fn start_preset_mapper(home: &tempfile::TempDir, room: &str) -> Startup {
        let mut opts = options(&["tsunami.thebigwave.net", "8023"]).unwrap().unwrap();
        opts.home = home.path().to_owned();
        let relay = script_io::peers::Relay::new(false);
        let mut game = prepare(&opts, &relay, None).unwrap();
        let session = &mut game.session;
        session.connect_with_transport(&opts.host, opts.port, mud_client::Transport::Tls);
        session.receive(b"\xff\xfb\xc9").unwrap();
        assert!(tsunami_packet(session, room).contains("Map.Sync"));
        game
    }

    #[tokio::test]
    async fn preset_mapper_also_loads_for_browser_passkey_sessions() {
        let home = tempfile::tempdir().unwrap();
        let mut opts = options(&["tsunami.thebigwave.net", "8023", "--tls", "--tsunami-passkey"])
            .unwrap()
            .unwrap();
        assert!(opts.passkey.is_some());
        opts.home = home.path().to_owned();
        let mut game = prepare(&opts, &script_io::peers::Relay::new(false), None).unwrap();
        let session = &mut game.session;
        session.connect_with_transport(&opts.host, opts.port, mud_client::Transport::Tls);
        session.receive(b"\xff\xfb\xc9").unwrap();
        assert!(tsunami_packet(session, LIVE_ROOM).contains("Map.Sync"));
        assert_eq!(session.profile.map.borrow().rooms.room_count(), 1);
    }

    #[tokio::test]
    async fn preset_mapper_stands_aside_for_a_script_with_its_own_map() {
        for (off, on) in [
            (
                "assert(setConfig('mistBuiltInMap',false))",
                "assert(setConfig('mistBuiltInMap',true))",
            ),
            (
                "mudlet=mudlet or {}; mudlet.mapper_script=true",
                "mudlet.mapper_script=nil",
            ),
        ] {
            let home = tempfile::tempdir().unwrap();
            let mut game = start_preset_mapper(&home, LIVE_ROOM);
            let s = &mut game.session;
            s.lua.load(off).exec().unwrap();
            tsunami_packet(s, EAST_ROOM);
            assert_eq!(s.profile.map.borrow().rooms.room_count(), 1, "{off}");
            s.lua.load(on).exec().unwrap();
            tsunami_packet(s, EAST_ROOM);
            assert_eq!(s.profile.map.borrow().rooms.room_count(), 2, "{on}");
        }
    }

    fn tsunami_map_batch(session: &mut Session, rows: &[&str]) {
        let key: String = session
            .lua
            .load("return getMapUserData('tsunami.map_id')")
            .eval()
            .unwrap();
        let total = rows.len();
        let rooms = rows.join(",");
        for packet in [
            format!(r#"Map.Begin {{"map":"{key}","scope":"character","full":1,"total":{total}}}"#),
            format!(r#"Map.Rooms {{"map":"{key}","rooms":[{rooms}]}}"#),
            format!(r#"Map.End {{"map":"{key}","sent":{total}}}"#),
        ] {
            tsunami_packet(session, &packet);
        }
    }

    #[tokio::test]
    async fn preset_mapper_repeated_syncs_do_not_pile_up_map_files() {
        let home = tempfile::tempdir().unwrap();
        let mut game = start_preset_mapper(&home, LIVE_ROOM);
        let s = &mut game.session;
        // Lua saveMap() names a file after the second it is written in.
        for _ in 0..3 {
            tsunami_map_batch(s, &[r#"[64,"Town",-3,0,0,{"east":66},{},[]]"#]);
            std::thread::sleep(Duration::from_millis(1100));
        }
        let dir = s.profile.map.borrow().profile_dir.clone().unwrap().join("map");
        let files: Vec<_> = std::fs::read_dir(&dir)
            .unwrap()
            .map(|f| f.unwrap().file_name())
            .collect();
        assert_eq!(files, ["autosave.dat"]);
    }

    const EAST_ROOM: &str = r#"room {"id":65,"areaid":"Town","placed":1,"x":-2,"y":0,"z":0,"exit_ids":{}}"#;
    const NEW_EAST_ROOM: &str = r#"room {"id":66,"areaid":"Town","placed":1,"x":-1,"y":0,"z":0,"exit_ids":{}}"#;

    #[tokio::test]
    async fn preset_mapper_replaces_pending_target_before_either_room_arrives() {
        let home = tempfile::tempdir().unwrap();
        let mut game = start_preset_mapper(&home, LIVE_ROOM);
        let s = &mut game.session;
        tsunami_map_batch(s, &[r#"[64,"Town",-3,0,0,{"east":66},{},[]]"#]);
        tsunami_packet(s, EAST_ROOM);
        s.lua
            .load("assert(not getRoomExits(1).east and getExitStubs(1)[0]==4)")
            .exec()
            .unwrap();
        tsunami_packet(s, NEW_EAST_ROOM);
        s.lua
            .load("assert(getRoomExits(1).east==getPlayerRoom() and #getExitStubs1(1)==0)")
            .exec()
            .unwrap();
    }

    #[tokio::test]
    async fn preset_mapper_keeps_link_and_pending_stub_when_batch_omits_exits() {
        let home = tempfile::tempdir().unwrap();
        let mut game = start_preset_mapper(&home, LIVE_ROOM);
        let s = &mut game.session;
        tsunami_packet(s, EAST_ROOM);
        tsunami_packet(
            s,
            r#"room {"id":64,"areaid":"Town","placed":1,"x":-3,"y":0,"z":0,"exit_ids":{"east":65,"north":67}}"#,
        );
        tsunami_map_batch(s, &[r#"[64,"Town",-3,0,0,{},{},[]]"#, r#"[65,"Town",-2,0,0,{},{},[]]"#]);
        s.lua
            .load("assert(getRoomExits(1).east==2 and getExitStubs(1)[0]==1)")
            .exec()
            .unwrap();
        tsunami_packet(
            s,
            r#"room {"id":67,"areaid":"Town","placed":1,"x":-3,"y":1,"z":0,"exit_ids":{}}"#,
        );
        s.lua
            .load("assert(getRoomExits(1).north==getPlayerRoom())")
            .exec()
            .unwrap();
    }

    #[tokio::test]
    async fn preset_mapper_updates_only_unedited_server_links() {
        let home = tempfile::tempdir().unwrap();
        let mut game = start_preset_mapper(&home, LIVE_ROOM);
        let s = &mut game.session;
        tsunami_packet(s, EAST_ROOM);
        tsunami_packet(s, NEW_EAST_ROOM);
        tsunami_packet(
            s,
            r#"room {"id":64,"areaid":"Town","placed":1,"x":-3,"y":0,"z":0,
                "exit_ids":{"east":65,"north":67,"south":68,"west":69,"up":70}}"#,
        );
        tsunami_map_batch(
            s,
            &[
                r#"[67,"Town",-3,1,0,{},{},[]]"#,
                r#"[68,"Town",-3,-1,0,{},{},[]]"#,
                r#"[69,"Town",-4,0,0,{},{},[]]"#,
                r#"[70,"Town",-3,0,1,{},{},[]]"#,
            ],
        );
        s.lua
            .load(
                r#"
                local exits = getRoomExits(1)
                assert(exits.east==2 and exits.north==4 and exits.south==5 and exits.west==6 and exits.up==7)
                assert(setDoor(1,"n",2))
                assert(lockExit(1,"s",true))
                assert(setExit(1,2,"w"))
                assert(setExit(1,-1,"up"))
                "#,
            )
            .exec()
            .unwrap();
        tsunami_map_batch(
            s,
            &[r#"[64,"Town",-3,0,0,{"east":66,"north":68,"south":67,"west":70,"up":70},{},[]]"#],
        );
        s.lua
            .load(
                r#"
                local exits = getRoomExits(1)
                assert(exits.east==3)
                assert(exits.north==4 and getDoors(1).n==2)
                assert(exits.south==5 and hasExitLock(1,"s"))
                assert(exits.west==2)
                assert(not exits.up and #getExitStubs1(1)==0)
                "#,
            )
            .exec()
            .unwrap();
    }

    #[tokio::test]
    async fn preset_mapper_resolves_saved_stub_without_replaying_source() {
        let home = tempfile::tempdir().unwrap();
        let mut first = start_preset_mapper(&home, LIVE_ROOM);
        tsunami_map_batch(&mut first.session, &[r#"[64,"Town",-3,0,0,{"east":65},{},[]]"#]);
        first.session.lua.load("assert(getExitStubs(1)[0]==4)").exec().unwrap();
        drop(first);

        let again = start_preset_mapper(&home, EAST_ROOM);
        again
            .session
            .lua
            .load("assert(getPlayerRoom()==2 and getRoomExits(1).east==2 and #getExitStubs1(1)==0)")
            .exec()
            .unwrap();
    }

    #[tokio::test]
    async fn preset_mapper_defers_to_packages_existing_maps_and_other_hosts() {
        for (host, setup) in [
            ("thebigwave.net", "TideglassUI={}"),
            ("tsunami.thebigwave.net", "TsunamiMapper={}"),
            ("thebigwave.net", "addRoom(1)"),
            ("tsunami.thebigwave.net.example", ""),
        ] {
            let home = tempfile::tempdir().unwrap();
            let mut opts = options(&[host, "22"]).unwrap().unwrap();
            opts.home = home.path().to_owned();
            let relay = script_io::peers::Relay::new(false);
            let mut game = prepare(&opts, &relay, None).unwrap();
            let s = &mut game.session;
            s.lua.load(setup).exec().unwrap();
            s.connect_with_transport(host, 22, mud_client::Transport::SshSubsystem);
            s.receive(b"\xff\xfb\xc9").unwrap();
            assert!(!tsunami_packet(s, LIVE_ROOM).contains("Map.Sync"));
            s.lua
                .load("assert(not getMapUserData('tsunami.map_id'))")
                .exec()
                .unwrap();
        }
    }

    #[tokio::test]
    #[ignore = "runs trusted TsunamiMapper.mpackage from TSUNAMI_PACKAGE_DIR"]
    async fn tsunami_server_map_survives_restart() {
        let home = tempfile::tempdir().unwrap();
        let mut opts = options(&["localhost", "23"]).unwrap().unwrap();
        opts.home = home.path().to_owned();
        opts.packages
            .push(PathBuf::from(env::var_os("TSUNAMI_PACKAGE_DIR").unwrap()).join("TsunamiMapper.mpackage"));
        let relay = script_io::peers::Relay::new(false);
        let mut first = prepare(&opts, &relay, None).unwrap();
        let session = &mut first.session;
        session.connect("localhost", 23);
        session.receive(b"\xff\xfb\xc9").unwrap();
        let id: String = session.lua.load("return TsunamiMapUpdater.mapId()").eval().unwrap();
        for packet in [
            r#"Map.Begin {"map":"ID","scope":"character","full":1,"total":2}"#,
            r#"Map.Rooms {"map":"ID","rooms":[[2483,"Cave",-2,-6,0,{"east":2476},{},[]]]}"#,
            r#"Map.Rooms {"map":"ID","rooms":[[2476,"Cave",-1,-6,0,{"west":2483,"north":999},{},[]]]}"#,
            r#"Map.End {"map":"ID","sent":2}"#,
        ] {
            let text = packet.replace("ID", &id);
            session
                .receive(&[&b"\xff\xfa\xc9"[..], text.as_bytes(), b"\xff\xf0"].concat())
                .unwrap();
        }
        assert_eq!(session.profile.map.borrow().rooms.room_count(), 2);
        drop(first);
        let next = prepare(&opts, &relay, None).unwrap();
        let loaded: String = next
            .session
            .lua
            .load(
                r#"
            local a,b=GrimoireMap.lookup("2483"),GrimoireMap.lookup("2476")
            assert(a and b and getRoomExits(a).east==b and getRoomExits(b).west==a)
            assert(getExitStubs(b)[0]==1)
            return TsunamiMapUpdater.mapId()
        "#,
            )
            .eval()
            .unwrap();
        assert_eq!(loaded, id);
    }

    #[test]
    fn mmcp_requires_a_specific_endpoint_and_live_session() {
        let args = |a: &[&str]| parse(a.iter().map(OsString::from));
        assert!(args(&["localhost", "23"]).unwrap().unwrap().mmcp.is_none());
        for invalid in [
            "0.0.0.0:4050",
            "[::]:4050",
            "[::ffff:0.0.0.0]:4050",
            "localhost:4050",
            "127.0.0.1:0",
        ] {
            assert!(args(&["localhost", "23", "--mmcp-listen", invalid]).is_err());
        }
        assert!(args(&["--replay", "file", "--mmcp-listen", "127.0.0.1:4050"]).is_err());
        assert!(args(&["localhost", "23", "--mmcp-listen", "127.0.0.1:4050"])
            .unwrap()
            .unwrap()
            .mmcp
            .is_some());
    }

    #[test]
    fn startup_map_reads_both_formats_and_keeps_files_intact() {
        use mud_core::map::{file, json, Map};
        let home = tempfile::tempdir().unwrap();
        let mut map = Map::new();
        map.profile_name = "demo".into();
        assert!(map.rooms.add_room(1));
        assert!(map.rooms.add_room(2));
        assert!(map.rooms.add_area_with_name(1, "Town"));
        assert!(map.rooms.set_room_area(1, 1));
        assert!(map.rooms.set_room_area(2, 1));
        map.player_room = Some(1);
        for (name, bytes) in [
            ("world.dat", file::save(&map, 20).unwrap()),
            ("world.JSON", json::save(&map).into_bytes()),
        ] {
            let path = home.path().join(name);
            fs::write(&path, &bytes).unwrap();
            let session = Session::new("demo", home.path()).unwrap();
            load_startup_map(&session, &path, None).unwrap();
            assert_eq!(session.profile.map.borrow().player_room, Some(1));
            load_startup_map(&session, &path, Some(2)).unwrap();
            assert_eq!(session.profile.map.borrow().player_room, Some(2));
            assert!(load_startup_map(&session, &path, Some(3)).is_err());
            assert_eq!(fs::read(path).unwrap(), bytes);
        }
    }

    #[test]
    fn startup_map_accepts_xml_and_applies_room_override() {
        let home = tempfile::tempdir().unwrap();
        let path = home.path().join("town.XML");
        let xml = r#"<map><areas><area id="1" name="Town"/></areas><rooms><room id="17" area="1" title="Pier"><coord x="1" y="2" z="0"/></room></rooms></map>"#;
        fs::write(&path, xml).unwrap();
        let session = Session::new("demo", home.path()).unwrap();
        load_startup_map(&session, &path, Some(17)).unwrap();
        assert_eq!(session.profile.map.borrow().player_room, Some(17));
        assert_eq!(fs::read_to_string(&path).unwrap(), xml);
    }

    #[test]
    fn startup_map_options_require_one_file_and_positive_room_id() {
        let opts = options(&["localhost", "23", "--room", "17", "--map", "town.json"])
            .unwrap()
            .unwrap();
        assert_eq!(opts.room, Some(17));
        assert_eq!(opts.map.as_deref(), Some(Path::new("town.json")));
        for flags in [
            &["--room", "1"][..],
            &["--map", "town", "--room", "0"],
            &["--map", "town", "--room", "-1"],
            &["--map", "town", "--map", "other"],
            &["--map", "town", "--room", "1", "--room", "2"],
        ] {
            assert!(options(&[&["localhost", "23"][..], flags].concat()).is_err());
        }
    }

    #[test]
    fn transcript_ui_and_lua_take_turns_without_reusing_a_stale_stop() {
        let home = tempfile::tempdir().unwrap();
        let session = Session::new("test", home.path()).unwrap();
        let windows = &session.profile.windows;
        let bg = windows.borrow().main.buffer.palette.bg;
        let snapshot = || windows.borrow().log.snapshot();
        let request = |revision, start| windows.borrow_mut().log.request(revision, start, true, true, bg);
        request(0, true);
        let first = snapshot();
        assert_eq!(first["html"], true);
        assert_eq!(first["timestamps"], true);
        session
            .lua
            .load("assert(startLogging(false)); assert(startLogging(true))")
            .exec()
            .unwrap();
        let other = snapshot();
        assert_ne!(first["path"], other["path"]);
        request(first["revision"].as_u64().unwrap(), false);
        assert_eq!(snapshot(), other);
        request(other["revision"].as_u64().unwrap(), false);
        assert_eq!(snapshot()["active"], false);
    }

    #[test]
    fn transcript_options_create_a_formatted_log_and_rejoin_lines() {
        let home = tempfile::tempdir().unwrap();
        let opts = options(&[
            "localhost",
            "4000",
            "--log",
            "html",
            "--log-timestamps",
            "--undo-server-wrap",
            "20",
        ])
        .unwrap()
        .unwrap();
        let mut session = Session::new("test", home.path()).unwrap();
        configure_transcript(&session, &opts).unwrap();
        session.connect("localhost", 4000);
        session.receive(b"Light across the sea\nsoftly.\n").unwrap();
        session.lua.load("assert(startLogging(false))").exec().unwrap();
        let file = std::fs::read_dir(home.path().join("logs"))
            .unwrap()
            .next()
            .unwrap()
            .unwrap()
            .path();
        assert_eq!(file.extension().unwrap(), "html");
        let html = std::fs::read_to_string(file).unwrap();
        assert!(html.contains("Light across the sea softly.") && html.contains("rgb(200,150,0)"));
        for args in [
            &["--log", "unknown"][..],
            &["--log-timestamps"],
            &["--undo-server-wrap", "19"],
            &["--undo-server-wrap", "501"],
            &["--log", "text", "--log", "html"],
        ] {
            assert!(options(&[&["localhost", "4000"][..], args].concat()).is_err());
        }
    }

    #[test]
    fn accepts_known_server_encodings_only() {
        assert_eq!(
            options(&["localhost", "4000", "--encoding", "latin1"])
                .unwrap()
                .unwrap()
                .encoding,
            "ISO-8859-1"
        );
        assert!(options(&["localhost", "4000", "--encoding", "utf-16"]).is_err());
    }

    #[test]
    fn web_console_can_opt_out_of_automatic_launch() {
        assert!(options(&["localhost", "23", "--no-browser"]).is_err());
        assert!(!options(&["localhost", "23", "--web"]).unwrap().unwrap().no_browser);
        assert!(
            options(&["localhost", "23", "--no-browser", "--web"])
                .unwrap()
                .unwrap()
                .no_browser
        );
    }

    #[test]
    fn requires_valid_port_and_plain_profile_name() {
        for port in ["0", "65536", "oops"] {
            assert!(options(&["localhost", port]).is_err());
        }
        for name in ["", ".", "..", "../escape", "two/names", "/absolute"] {
            assert!(options(&["localhost", "4000", "--profile", name]).is_err());
        }
        assert!(options(&["--help"]).unwrap().is_none());
    }

    #[test]
    fn rejects_conflicting_or_misplaced_transport_options() {
        for flags in [
            &["--tls", "--ssh", "guest"][..],
            &["--tls-ca", "ca.pem"],
            &["--ssh-password"],
            &["--ssh", "guest", "--ssh-password", "--reconnect"],
            &["--accept-new"],
            &["--subsystem", "mud"],
            &["--ssh", "guest", "--identity", "key", "--ssh-password"],
            &["--profile", "--tls"],
            &["--download-assets"],
            &["--asset-dir", "assets"],
            &["--package", "a", "--download-assets", "--asset-dir", "assets"],
            &["--package", "a", "--asset-dir", "assets", "--download-assets"],
            &["--ssh", "--tls"],
            &["--identity", "key"],
        ] {
            let args = [&["localhost", "4000"][..], flags].concat();
            assert!(options(&args).is_err(), "{args:?}");
        }
    }

    #[test]
    fn scripts_are_explicit_and_home_is_the_exact_profile_path() {
        let basic = options(&["::1", "4000", "--home", "local"]).unwrap().unwrap();
        assert_eq!(basic.home, std::path::absolute("local").unwrap());
        assert_eq!(basic.name, "default");
        assert!(basic.script.is_none());
        let scripted = options(&[
            "::1",
            "4000",
            "--home",
            "local",
            "--profile",
            "Räine",
            "--script",
            "init.lua",
        ])
        .unwrap()
        .unwrap();
        assert_eq!(scripted.script.as_deref(), Some(Path::new("init.lua")));
        assert_eq!(scripted.name, "Räine");
        assert!(options(&["localhost", "4000", "--script"]).is_err());
    }
}
