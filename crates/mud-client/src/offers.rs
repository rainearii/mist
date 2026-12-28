//! Packages the game offers. The player answers each one, and only this file
//! acts on the answer: nothing here is registered with Lua. What the player
//! asked to be remembered is stored outside the profile, where a package or a
//! shared profile cannot change it. `maps` does the same for a map.
#[cfg(target_os = "emscripten")]
use crate::web::reqwest;
use crate::{
    attempts::notice,
    host_dir,
    package_manager::{self, shown},
    storage::Storage,
    Session,
};
use mud_lua::package_offer::{folded, same_name, PackageOffer};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    cell::RefCell,
    collections::{HashSet, VecDeque},
    io,
    net::IpAddr,
    path::{Path, PathBuf},
    rc::Rc,
    sync::Arc,
    time::{Duration, Instant},
};
use tokio::sync::{oneshot, Notify};

pub mod maps;

/// A key or click meant for the game must not answer a prompt that just appeared.
const SETTLE: Duration = Duration::from_millis(600);
const MAX_WAITING: usize = 4;
/// Prompts and automatic installs together, however often the game offers.
const MAX_ASKS: usize = 5;
const ASK_WINDOW: Duration = Duration::from_secs(600);
const MAX_REFUSALS: usize = 3;
const MAX_ENTRIES: usize = 1000;
const MAX_INSTALLED: usize = 50;
const PROXY_OFF: &str = "M*st now ignores packages that games offer while you use a proxy. To change this, open Package Manager, Game choices, or type /package proxy on.\n";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Choice {
    Ask,
    Always,
    Never,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Answer {
    Once,
    Always,
    Later,
    Never,
    /// Turns every offer off while the game is reached through a proxy.
    NoProxy,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Book {
    version: u32,
    /// Ignore offers, and earlier "always" answers, while a proxy is in use.
    #[serde(default)]
    off_with_proxy: bool,
    entries: Vec<Entry>,
}

/// One package of one game.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Entry {
    game: String,
    name: String,
    choice: Choice,
    /// Where "always" may download from: see `place`. Older files name only
    /// the website, which matches nothing, so M*st asks once more.
    site: Option<String>,
    installed: Vec<Installed>,
}

/// What this game installed, and in which profile.
#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Installed {
    home: String,
    package: String,
    version: String,
    sha256: String,
}

fn same(entry: &Entry, game: &str, name: &str) -> bool {
    entry.game == game && same_name(&entry.name, name)
}

impl Book {
    fn open(dir: &Path) -> io::Result<(Storage, Self)> {
        let file = Storage::open(&dir.join("packages.json"))?;
        let book = match file.contents() {
            None => Self {
                version: 1,
                off_with_proxy: false,
                entries: vec![],
            },
            Some(bytes) => serde_json::from_slice(bytes)?,
        };
        if book.version != 1 {
            return Err(io::Error::other("unknown version of the package choices"));
        }
        Ok((file, book))
    }

    fn set_proxy(dir: &Path, off: bool) -> io::Result<()> {
        let (mut file, mut book) = Self::open(dir)?;
        book.off_with_proxy = off;
        file.save(&serde_json::to_vec_pretty(&book)?)
    }

    fn change(dir: &Path, game: &str, name: &str, change: impl FnOnce(&mut Entry)) -> io::Result<()> {
        let (mut file, mut book) = Self::open(dir)?;
        let at = match book.entries.iter().position(|e| same(e, game, name)) {
            Some(at) => at,
            None => {
                if book.entries.len() >= MAX_ENTRIES {
                    let old = book.entries.iter().position(|e| e.choice == Choice::Ask);
                    book.entries
                        .remove(old.ok_or_else(|| io::Error::other("too many remembered packages"))?);
                }
                book.entries.push(Entry {
                    game: game.into(),
                    name: name.into(),
                    choice: Choice::Ask,
                    site: None,
                    installed: vec![],
                });
                book.entries.len() - 1
            }
        };
        change(&mut book.entries[at]);
        file.save(&serde_json::to_vec_pretty(&book)?)
    }
}

#[derive(Clone)]
struct Pending {
    id: u64,
    game: String,
    name: String,
    version: String,
    description: String,
    url: reqwest::Url,
    upgrade: bool,
    /// A package from elsewhere that this one would replace.
    replaces: Option<String>,
    /// The name inside the downloaded file, when that is why we ask again.
    actual: Option<String>,
    /// Already downloaded, after the player's first answer.
    bytes: Option<Vec<u8>>,
}

impl Pending {
    fn secure(&self) -> bool {
        self.url.scheme() == "https"
    }

    fn site(&self) -> String {
        self.url.origin().ascii_serialization()
    }

    fn place(&self) -> String {
        place(&self.url, &self.version)
    }

    fn label(&self) -> String {
        format!("“{}” (version {})", self.name, self.version)
    }
}

/// The address of a download, with `*` for the version in its last folder that
/// has one and in the query. The rest must stay the same, since one website can
/// hold files from many people.
fn place(url: &reqwest::Url, version: &str) -> String {
    let version = version.strip_prefix(['v', 'V']).unwrap_or(version);
    // The game chooses the version, so it must not be able to hide a path.
    let plain = version.contains(|c: char| c.is_ascii_digit())
        && version
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_' | '+'));
    let general = |part: &str| {
        let start = part.strip_suffix(version).filter(|_| plain)?;
        matches!(start, "" | "v" | "V").then(|| format!("{start}*"))
    };
    let mut path: Vec<_> = url.path().split('/').map(str::to_owned).collect();
    let folders = path.len() - 1;
    if let Some((part, new)) = path[..folders]
        .iter_mut()
        .rev()
        .find_map(|p| general(p).map(|new| (p, new)))
    {
        *part = new;
    }
    let mut place = url.origin().ascii_serialization() + &path.join("/");
    if let Some(query) = url.query() {
        let query = query.split('&').map(|pair| match pair.split_once('=') {
            Some((name, value)) => format!("{name}={}", general(value).unwrap_or_else(|| value.into())),
            None => pair.into(),
        });
        place = format!("{place}?{}", query.collect::<Vec<_>>().join("&"));
    }
    place
}

struct Asking {
    offer: Pending,
    shown: Option<Instant>,
    printed: bool,
}

struct Work {
    offer: Pending,
    download: Option<oneshot::Receiver<io::Result<Vec<u8>>>>,
}

struct Done {
    offer: Pending,
    package: String,
    sha256: String,
    /// The version it replaced, if that was still installed.
    from: Option<String>,
}

type Configure = Arc<dyn Fn(reqwest::ClientBuilder) -> reqwest::ClientBuilder + Send + Sync>;

pub struct Offers {
    dir: Option<PathBuf>,
    home: String,
    web: bool,
    /// The game is reached through a proxy, which downloads do not use.
    proxied: bool,
    /// The address this connection really goes to, if known.
    peer: Option<IpAddr>,
    next: u64,
    waiting: VecDeque<Pending>,
    asking: Option<Asking>,
    /// The question a new connection took away. A typed answer may be for it.
    dropped: Option<(String, reqwest::Url)>,
    work: Option<Work>,
    done: Option<Done>,
    /// Answered with "not this time", or failed, since the client started.
    declined: HashSet<(String, String)>,
    asked: VecDeque<Instant>,
    quiet: bool,
    refusals: usize,
    maps: maps::Maps,
    wake: Arc<Notify>,
    configure: Configure,
}

type Shared = Rc<RefCell<Offers>>;

enum Verdict {
    Skip,
    Install,
    Ask(Option<String>),
}

fn game(session: &Session) -> String {
    let state = session.profile.automation.borrow();
    let (host, port) = &state.server;
    format!("{}:{port}", host.trim_end_matches('.').to_ascii_lowercase())
}

/// The package that `name` would replace, unless this offer installed it.
fn foreign(session: &Session, name: &str, record: Option<&Installed>) -> Option<package_manager::Existing> {
    package_manager::existing(session, name)
        .filter(|old| !record.is_some_and(|r| r.package == old.name && r.sha256 == old.sha256))
}

/// Starts offers for this run of the client. Replays never call this.
pub fn attach(session: &Session, home: &Path, web: bool, proxied: bool) {
    let dir = match host_dir::open(home, "offers") {
        Ok(dir) => Some(dir),
        Err(error) => {
            eprintln!("Package choices cannot be remembered: {error}");
            None
        }
    };
    let home = home.canonicalize().unwrap_or_else(|_| home.to_owned());
    let offers = Offers::shared(dir, &home, web);
    offers.borrow_mut().proxied = proxied;
    session.lua.set_app_data(offers);
}

/// Moves the offers to the profile that replaced this one.
pub fn carry(from: &Session, to: &Session) {
    if let Some(offers) = shared(from) {
        to.lua.set_app_data(offers);
    }
}

fn shared(session: &Session) -> Option<Shared> {
    session.lua.app_data_ref::<Shared>().map(|s| s.clone())
}

pub fn wake(session: &Session) -> Arc<Notify> {
    shared(session).map_or_else(Default::default, |s| s.borrow().wake.clone())
}

pub fn peer(session: &Session, ip: Option<IpAddr>) {
    if let Some(offers) = shared(session) {
        offers.borrow_mut().peer = ip;
    }
}

#[cfg(test)]
pub fn known_peer(session: &Session) -> Option<IpAddr> {
    shared(session).and_then(|offers| offers.borrow().peer)
}

/// A new connection starts without the last one's questions.
pub fn connected(session: &mut Session) {
    session.package_offers.clear();
    session.map_offer = None;
    if let Some(offers) = shared(session) {
        let mut offers = offers.borrow_mut();
        offers.maps.connected();
        offers.waiting.clear();
        if let Some(asking) = offers.asking.take().filter(|a| a.shown.is_some()) {
            offers.dropped = Some((asking.offer.name, asking.offer.url));
        }
    }
}

/// Reads new offers and moves the current one on. True once a package has been
/// saved and the profile must be reloaded.
pub fn tick(session: &mut Session) -> bool {
    let new = std::mem::take(&mut session.package_offers);
    let map = session.map_offer.take();
    let Some(offers) = shared(session) else { return false };
    let mut offers = offers.borrow_mut();
    for offer in new {
        offers.receive(session, offer);
    }
    if let Some(url) = map {
        offers.receive_map(session, &url);
    }
    if session.remote_echo {
        if let Some(asking) = &mut offers.asking {
            asking.shown = None;
        }
        offers.maps.hide();
        return false;
    }
    if offers.finish(session) {
        return true;
    }
    while offers.asking.is_none() && offers.work.is_none() {
        let Some(next) = offers.waiting.pop_front() else { break };
        offers.start(session, next);
    }
    offers.show(session);
    drop(offers);
    maps::tick(session);
    false
}

/// For the page. Nothing while the game hides input.
pub fn snapshot(session: &Session) -> Value {
    let Some(offers) = shared(session) else {
        return Value::Null;
    };
    let offers = offers.borrow();
    if session.remote_echo || !session.profile.automation.borrow().connected {
        return Value::Null;
    }
    let Some(asking) = offers.asking.as_ref().filter(|a| a.shown.is_some()) else {
        return Value::Null;
    };
    let offer = &asking.offer;
    json!({"id":offer.id, "name":offer.name, "version":offer.version, "description":offer.description,
        "site":offer.site(), "secure":offer.secure(), "direct":offers.proxied, "replaces":offer.replaces.as_deref().map(shown), "actual":offer.actual,
        "always":offers.always(offer), "remember":offers.dir.is_some()})
}

/// The page's answer. An old or too early one does nothing.
pub fn respond(session: &Session, id: u64, answer: Answer) {
    if session.remote_echo {
        return;
    }
    if let Some(offers) = shared(session) {
        let mut offers = offers.borrow_mut();
        let ready = offers
            .asking
            .as_ref()
            .is_some_and(|a| a.offer.id == id && a.shown.is_some_and(|t| t.elapsed() >= SETTLE));
        if ready {
            offers.answer(session, answer);
        }
    }
}

/// Answers typed in the terminal client. False sends the line to the game.
pub fn typed(session: &Session, line: &str) -> bool {
    if maps::typed(session, line) {
        return true;
    }
    let Some(rest) = line.trim().strip_prefix("/package ") else {
        return false;
    };
    let Some(offers) = shared(session).filter(|_| !session.remote_echo) else {
        return false;
    };
    let mut offers = offers.borrow_mut();
    let (here, list) = (game(session), offers.entries().unwrap_or_default());
    // Until this game has offered something, the line may be its own command.
    if offers.asked.is_empty() && !offers.off_with_proxy() && !list.iter().any(|e| e.game == here) {
        return false;
    }
    let rest = rest.trim();
    let answer = match rest {
        "install" => Answer::Once,
        "always" => Answer::Always,
        "later" => Answer::Later,
        "never" => Answer::Never,
        "proxy on" | "proxy off" => {
            let off = rest.ends_with("off");
            let message = match offers.set_proxy(off) {
                Ok(()) if off => PROXY_OFF.into(),
                Ok(()) => "Games you reach through a proxy can offer packages again.\n".into(),
                Err(error) => format!("{error}\n"),
            };
            notice(session, &message);
            return true;
        }
        _ => {
            let mut list = list.iter().filter(|e| e.game == here && e.choice != Choice::Ask);
            if rest == "choices" {
                let mut text = String::new();
                for e in list {
                    let choice = if e.choice == Choice::Always {
                        "always install"
                    } else {
                        "never install"
                    };
                    text += &format!("{}: {choice}\n", e.name);
                }
                if offers.off_with_proxy() {
                    text += "While you use a proxy: all offers are ignored\n";
                }
                if text.is_empty() {
                    text = "No package choices are remembered for this game.\n".into();
                }
                notice(session, &text);
                return true;
            }
            let Some(name) = rest.strip_prefix("ask ").map(str::trim) else {
                return false;
            };
            let Some(entry) = list.find(|e| same_name(&e.name, name)) else {
                notice(session, "No choice is remembered for that package.\n");
                return true;
            };
            let message = match offers.choose(&here, &entry.name, Choice::Ask) {
                Ok(()) => format!("M*st will ask again about “{}”.\n", entry.name),
                Err(error) => format!("{error}\n"),
            };
            notice(session, &message);
            return true;
        }
    };
    let dropped = offers.dropped.take();
    let Some((asking, shown)) = offers.asking.as_ref().and_then(|a| Some((a, a.shown?))) else {
        offers.dropped = dropped;
        notice(session, "No package is waiting for an answer.\n");
        return true;
    };
    let offer = &asking.offer;
    if shown.elapsed() < SETTLE || dropped.is_some_and(|(name, url)| name != offer.name || url != offer.url) {
        let text = format!(
            "The question is about {} now. Type your answer again if you meant that one.\n",
            offer.label()
        );
        notice(session, &text);
        return true;
    }
    offers.answer(session, answer);
    true
}

/// The remembered choices, for the package window.
pub fn choices(session: &Session) -> Result<Value, String> {
    let offers = shared(session).ok_or("Package choices are not available here.")?;
    let offers = offers.borrow();
    let entries = offers.entries().map_err(|e| e.to_string())?;
    Ok(json!({"proxy": !offers.off_with_proxy(), "choices": entries.iter()
        .filter(|e| e.choice != Choice::Ask)
        .map(|e| json!({"game":e.game, "name":e.name, "choice":e.choice, "site":e.site}))
        .collect::<Vec<_>>()}))
}

pub fn choose(session: &Session, game: &str, name: &str, choice: Choice) -> Result<Value, String> {
    shared(session)
        .ok_or("Package choices are not available here.")?
        .borrow_mut()
        .choose(game, name, choice)?;
    choices(session)
}

/// Whether games reached through a proxy may offer packages.
pub fn set_proxy(session: &Session, allow: bool) -> Result<Value, String> {
    shared(session)
        .ok_or("Package choices are not available here.")?
        .borrow_mut()
        .set_proxy(!allow)?;
    choices(session)
}

/// After the profile was reloaded with the new package.
pub fn installed(session: &mut Session) {
    let Some(done) = shared(session).and_then(|s| s.borrow_mut().done.take()) else {
        return;
    };
    let offers = shared(session).expect("offers");
    offers
        .borrow()
        .record(session, &done.offer, &done.package, &done.sha256);
    let (package, version) = (&done.package, &done.offer.version);
    let what = match &done.from {
        Some(from) => format!("Updated “{package}” from version {from} to {version}"),
        None => format!("Installed “{package}” (version {version})"),
    };
    let text = format!("{what}, offered by the game. You can remove it in Package Manager.\n");
    notice(session, &text);
    session.server_gui_installed(&done.package);
}

/// The profile did not load with the package, so the old list is back.
pub fn failed(session: &Session, error: &str) {
    if let Some(offers) = shared(session) {
        let mut offers = offers.borrow_mut();
        if let Some(done) = offers.done.take() {
            offers.give_up(session, &done.offer, error);
        }
    }
}

impl Offers {
    fn shared(dir: Option<PathBuf>, home: &Path, web: bool) -> Shared {
        Rc::new(RefCell::new(Self {
            dir,
            home: home.to_string_lossy().into_owned(),
            web,
            proxied: false,
            peer: None,
            next: 0,
            waiting: VecDeque::new(),
            asking: None,
            dropped: None,
            work: None,
            done: None,
            declined: HashSet::new(),
            asked: VecDeque::new(),
            quiet: false,
            refusals: 0,
            maps: Default::default(),
            wake: Default::default(),
            configure: Arc::new(|builder| builder),
        }))
    }

    fn entries(&self) -> io::Result<Vec<Entry>> {
        match &self.dir {
            Some(dir) => Ok(Book::open(dir)?.1.entries),
            None => Ok(vec![]),
        }
    }

    /// An unreadable file is reported when the offer is assessed.
    fn off_with_proxy(&self) -> bool {
        self.dir
            .as_ref()
            .and_then(|dir| Book::open(dir).ok())
            .is_some_and(|(_, book)| book.off_with_proxy)
    }

    fn set_proxy(&mut self, off: bool) -> Result<(), String> {
        let dir = self.dir.as_ref().ok_or("Package choices cannot be saved here.")?;
        Book::set_proxy(dir, off).map_err(|e| format!("The choice could not be saved: {e}"))?;
        if off && self.proxied {
            self.waiting.clear();
            self.asking = None;
            self.maps.drop_question();
        }
        Ok(())
    }

    fn choose(&mut self, game: &str, name: &str, choice: Choice) -> Result<(), String> {
        let error = |e: io::Error| format!("The choice could not be saved: {e}");
        let entries = self.entries().map_err(error)?;
        let entry = entries
            .iter()
            .find(|e| same(e, game, name))
            .ok_or("No choice is remembered for that package.")?;
        if choice == Choice::Always && entry.site.is_none() {
            return Err("Choose “Always install from this game” the next time the game offers this package.".into());
        }
        let dir = self.dir.as_ref().expect("an entry was read");
        Book::change(dir, game, name, |e| e.choice = choice).map_err(error)?;
        self.declined.remove(&key(game, name));
        Ok(())
    }

    fn always(&self, offer: &Pending) -> bool {
        self.dir.is_some() && offer.secure() && offer.replaces.is_none()
    }

    fn refuse(&mut self, session: &Session, reason: &str) {
        if self.refusals < MAX_REFUSALS {
            self.refusals += 1;
            notice(session, &format!("The game offered a package, but {reason}\n"));
        }
    }

    fn give_up(&mut self, session: &Session, offer: &Pending, error: &str) {
        self.declined.insert(key(&offer.game, &offer.name));
        notice(session, &format!("{} was not installed. {error}\n", offer.label()));
    }

    fn receive(&mut self, session: &Session, offer: PackageOffer) {
        if cfg!(target_os = "emscripten") {
            if self.refusals == 0 {
                self.refuse(session, "the browser version of M*st cannot install it.");
            }
            return;
        }
        if self.proxied && self.off_with_proxy() {
            return;
        }
        if !package_manager::valid_name(&offer.name) {
            return self.refuse(session, "its address does not name one.");
        }
        let game = game(session);
        let known = |p: &Pending| p.game == game && same_name(&p.name, &offer.name);
        if self.declined.contains(&key(&game, &offer.name))
            || self.waiting.iter().any(known)
            || self.asking.as_ref().is_some_and(|a| known(&a.offer))
            || self.work.as_ref().is_some_and(|w| known(&w.offer))
        {
            return;
        }
        // Mudlet takes a file name with plain spaces.
        let url = offer.url.replace(' ', "%20");
        let url = crate::sharing::destination(&url).and_then(|url| reqwest::Url::parse(&url).ok());
        let Some(url) = url else {
            return self.refuse(session, "M*st can only download from a normal web address.");
        };
        if !public(&url, self.peer) {
            return self.refuse(session, "its address is on a private network, so M*st ignored it.");
        }
        if self.waiting.len() >= MAX_WAITING {
            return;
        }
        self.next += 1;
        self.waiting.push_back(Pending {
            id: self.next,
            game,
            name: offer.name,
            version: offer.version,
            description: offer.description,
            url,
            upgrade: offer.upgrade,
            replaces: None,
            actual: None,
            bytes: None,
        });
    }

    fn assess(&self, session: &Session, offer: &Pending) -> io::Result<Verdict> {
        let entries = self.entries()?;
        let entry = entries.iter().find(|e| same(e, &offer.game, &offer.name));
        if entry.is_some_and(|e| e.choice == Choice::Never) {
            return Ok(Verdict::Skip);
        }
        let record = entry.and_then(|e| e.installed.iter().find(|i| i.home == self.home));
        let ours = record.filter(|r| package_manager::is_installed(session, &r.package, &r.sha256));
        if let Some(ours) = ours {
            if ours.version == offer.version || !offer.upgrade {
                return Ok(Verdict::Skip);
            }
        } else if let Some(old) = foreign(session, &offer.name, record) {
            return Ok(if offer.upgrade || !old.running {
                Verdict::Ask(Some(old.name))
            } else {
                Verdict::Skip
            });
        }
        // The player removed or replaced what this game installed: ask first.
        let removed = record.is_some() && ours.is_none();
        let trusted = entry.is_some_and(|e| e.choice == Choice::Always && e.site.as_ref() == Some(&offer.place()));
        // Without encryption, someone on the network can pose as the game.
        let encrypted = {
            let state = session.profile.automation.borrow();
            state.connected && state.transport != mud_client::Transport::Telnet
        };
        Ok(if trusted && offer.secure() && encrypted && !removed {
            Verdict::Install
        } else {
            Verdict::Ask(None)
        })
    }

    fn start(&mut self, session: &Session, mut offer: Pending) {
        let verdict = match self.assess(session, &offer) {
            Ok(Verdict::Skip) => return,
            Ok(verdict) => verdict,
            Err(error) => {
                // Unreadable answers may include a "never".
                let reason = format!("your saved package choices could not be read, so M*st ignored it. {error}");
                return self.refuse(session, &reason);
            }
        };
        while self.asked.front().is_some_and(|t| t.elapsed() > ASK_WINDOW) {
            self.asked.pop_front();
            self.quiet = false;
        }
        if self.asked.len() >= MAX_ASKS {
            if !std::mem::replace(&mut self.quiet, true) {
                notice(
                    session,
                    "The game keeps offering packages. M*st will ignore them for a while.\n",
                );
            }
            return;
        }
        self.asked.push_back(Instant::now());
        match verdict {
            Verdict::Ask(replaces) => {
                offer.replaces = replaces;
                self.ask(offer);
            }
            Verdict::Install => {
                notice(
                    session,
                    &format!(
                        "Installing {} from {}, as you chose for this game.\n",
                        offer.label(),
                        offer.site()
                    ),
                );
                self.fetch(offer);
            }
            Verdict::Skip => {}
        }
    }

    fn ask(&mut self, offer: Pending) {
        self.asking = Some(Asking {
            offer,
            shown: None,
            printed: false,
        });
    }

    fn show(&mut self, session: &Session) {
        let always = self.asking.as_ref().is_some_and(|a| self.always(&a.offer));
        let (web, remember, proxied) = (self.web, self.dir.is_some(), self.proxied);
        let Some(asking) = &mut self.asking else { return };
        asking.shown.get_or_insert_with(Instant::now);
        if web || std::mem::replace(&mut asking.printed, true) {
            return;
        }
        let offer = &asking.offer;
        let mut text = format!(
            "\nThe game wants to install a package: {}\nIt comes from {}\n",
            offer.label(),
            offer.site()
        );
        if !offer.description.is_empty() {
            text += &format!("The game says: “{}”\n", offer.description);
        }
        if let Some(actual) = &offer.actual {
            text += &format!("The downloaded file calls itself “{actual}”.\n");
        }
        if let Some(old) = &offer.replaces {
            text += &format!(
                "It would replace “{}”, which you did not get from this offer.\n",
                shown(old)
            );
        }
        if !offer.secure() {
            text += "Warning: the download is not protected. Someone on the network could change it.\n";
        }
        if proxied {
            text += "The download does not go through your proxy.\n";
        }
        text += "A package can change how M*st looks and can run scripts on this computer.\nType one of these:\n";
        text += "  /package install  install it now, and ask again about the next version\n";
        if always {
            text += "  /package always   install it now, and later versions from the same place\n                      (still asks if your connection to the game is not encrypted)\n";
        }
        text += "  /package later    do not install it now\n";
        if remember {
            text += "  /package never    do not ask about this package from this game again\n";
        }
        if remember && proxied {
            text += "  /package proxy off   ignore packages from every game while you use a proxy\n";
        }
        notice(session, &text);
    }

    fn answer(&mut self, session: &Session, answer: Answer) {
        let Some(asking) = &self.asking else { return };
        let offer = asking.offer.clone();
        if answer == Answer::NoProxy {
            if !self.proxied {
                return;
            }
            match self.set_proxy(true) {
                Ok(()) => notice(session, PROXY_OFF),
                Err(error) => {
                    self.asking = None;
                    self.give_up(session, &offer, &error);
                }
            }
            return;
        }
        let choice = match answer {
            Answer::Always if !self.always(&offer) => {
                notice(session, "“Always” is not possible for this offer.\n");
                return;
            }
            Answer::Always => Some((Choice::Always, Some(offer.place()))),
            Answer::Never => Some((Choice::Never, None)),
            _ => None,
        };
        self.asking = None;
        if let Some((choice, site)) = choice {
            let saved = match &self.dir {
                Some(dir) => Book::change(dir, &offer.game, &offer.name, |e| {
                    e.choice = choice;
                    e.site = site.or(e.site.take());
                }),
                None => Err(io::Error::other("no settings folder")),
            };
            if let Err(error) = saved {
                notice(session, &format!("Your choice could not be remembered: {error}\n"));
            }
        }
        match answer {
            Answer::Once | Answer::Always => self.fetch(offer),
            Answer::Later | Answer::Never | Answer::NoProxy => {
                self.declined.insert(key(&offer.game, &offer.name));
            }
        }
    }

    fn fetch(&mut self, offer: Pending) {
        let (tx, rx) = oneshot::channel();
        #[cfg(not(target_os = "emscripten"))]
        if offer.bytes.is_none() {
            let (url, peer, configure, wake) =
                (offer.url.clone(), self.peer, self.configure.clone(), self.wake.clone());
            tokio::spawn(async move {
                let _ = tx.send(crate::fetch::offered(url, mud_package::MAX_ARCHIVE as usize, peer, &*configure).await);
                wake.notify_one();
            });
        }
        self.work = Some(Work {
            download: offer.bytes.is_none().then_some(rx),
            offer,
        });
    }

    fn finish(&mut self, session: &Session) -> bool {
        // Leave a review the player has open alone until it is closed.
        if self.work.is_none() || package_manager::reviewing(session) {
            return false;
        }
        let work = self.work.as_mut().expect("checked");
        if let Some(rx) = &mut work.download {
            let result = match rx.try_recv() {
                Err(oneshot::error::TryRecvError::Empty) => return false,
                Err(_) => Err(io::Error::other("The download stopped.")),
                Ok(result) => result,
            };
            match result {
                Ok(bytes) => work.offer.bytes = Some(bytes),
                Err(error) => {
                    let offer = self.work.take().expect("checked").offer;
                    self.give_up(session, &offer, &error.to_string());
                    return false;
                }
            }
        }
        let offer = self.work.take().expect("checked").offer;
        match self.install(session, offer.clone()) {
            Ok(reload) => reload,
            Err(error) => {
                package_manager::clear_review(session);
                self.give_up(session, &offer, &error);
                false
            }
        }
    }

    fn install(&mut self, session: &Session, mut offer: Pending) -> Result<bool, String> {
        let bytes = offer.bytes.clone().unwrap_or_default();
        let kind = if bytes.starts_with(b"PK") { "mpackage" } else { "xml" };
        let review = package_manager::Request::Review {
            filename: format!("{}.{kind}", offer.name),
            bytes,
        };
        let (reply, _) = package_manager::run(session, review)?;
        let text = |v: &Value| v.as_str().unwrap_or_default().to_owned();
        let package = text(&reply["candidate"]["name"]);
        let sha256 = text(&reply["candidate"]["sha256"]);
        if package_manager::is_installed(session, &package, &sha256) {
            package_manager::clear_review(session);
            self.record(session, &offer, &package, &sha256);
            notice(session, &format!("“{package}” is already installed.\n"));
            return Ok(false);
        }
        let entries = self.entries().map_err(|e| e.to_string())?;
        let entry = entries.iter().find(|e| same(e, &offer.game, &offer.name));
        let record = entry.and_then(|e| e.installed.iter().find(|i| i.home == self.home));
        let replaces = foreign(session, &package, record).map(|old| old.name);
        let expected = match record {
            Some(record) => record.package == package,
            None => {
                same_name(&package, &offer.name)
                    || entry.is_some_and(|e| e.installed.iter().any(|i| i.package == package))
            }
        };
        let renamed = !expected && offer.actual.as_ref() != Some(&package);
        if renamed || replaces.is_some() && replaces != offer.replaces {
            // The question did not cover this, so ask again. Nothing is installed yet.
            package_manager::clear_review(session);
            self.next += 1;
            offer.id = self.next;
            offer.replaces = replaces;
            offer.actual = Some(package);
            self.ask(offer);
            self.show(session);
            return Ok(false);
        }
        let from = record
            .filter(|r| r.package == package && r.version != offer.version)
            .filter(|r| package_manager::is_installed(session, &r.package, &r.sha256))
            .map(|r| r.version.clone());
        let install = package_manager::Request::Install {
            sha256: sha256.clone(),
            revision: text(&reply["revision"]),
        };
        package_manager::run(session, install)?;
        offer.bytes = None;
        self.done = Some(Done {
            offer,
            package,
            sha256,
            from,
        });
        Ok(true)
    }

    fn record(&self, session: &Session, offer: &Pending, package: &str, sha256: &str) {
        let Some(dir) = &self.dir else { return };
        let saved = Book::change(dir, &offer.game, &offer.name, |e| {
            e.installed.retain(|i| i.home != self.home);
            if e.installed.len() >= MAX_INSTALLED {
                e.installed.remove(0);
            }
            e.installed.push(Installed {
                home: self.home.clone(),
                package: package.into(),
                version: offer.version.clone(),
                sha256: sha256.into(),
            });
        });
        if let Err(error) = saved {
            notice(
                session,
                &format!("The installed version could not be remembered: {error}\n"),
            );
        }
    }
}

fn key(game: &str, name: &str) -> (String, String) {
    (game.into(), folded(name))
}

/// Turns away an address that is plainly private before the player is asked.
/// The download checks what a name resolves to.
fn public(url: &reqwest::Url, game: Option<IpAddr>) -> bool {
    let host = url.host_str().unwrap_or_default().trim_end_matches('.');
    if host.eq_ignore_ascii_case("localhost") || host.to_ascii_lowercase().ends_with(".localhost") {
        return crate::fetch::reachable(std::net::Ipv4Addr::LOCALHOST.into(), game);
    }
    host.trim_start_matches('[')
        .trim_end_matches(']')
        .parse()
        .map_or(true, |ip| crate::fetch::reachable(ip, game))
}

#[cfg(test)]
#[path = "offers_tests.rs"]
mod tests;
