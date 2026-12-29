//! Triggers, aliases and timers: what a profile runs by itself.
//!
//! Mudlet keeps these as trees of objects (`TTrigger`, `TAlias`, `TTimer`)
//! that match text and call into Lua from inside the walk. Here the core only
//! decides: [`Trigger::matches`], [`Alias::matches`] and [`Timers::due`] say
//! what fires and with which captures, and never run a script. The caller
//! (the Lua layer) runs the scripts between those questions, so a script can
//! add, disable or kill any item while a line is being handled without the
//! core holding a reference to it.
//!
//! Not ported yet: filter chains, stay-open
//! ("fire length"), colour and Lua-condition patterns, offset
//! timers.

mod calendar;
mod index;
mod multiline;
pub use index::TriggerIndex;
pub use multiline::Multiline;

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::time::Duration;

/// Identifies an item within its own [`Store`]. Starts at 1; triggers,
/// aliases and timers each count separately, as in Mudlet.
pub type ItemId = i32;

/// One trigger, alias, timer or group of them.
#[derive(Debug, Clone)]
pub struct Item<T> {
    pub id: ItemId,
    pub name: String,
    pub parent: Option<ItemId>,
    pub children: Vec<ItemId>,
    /// Mudlet: `isActive()`. An item also needs every ancestor enabled to
    /// take part, see [`Store::is_live`].
    pub enabled: bool,
    /// Off only until the host restarts. Any other switch clears this.
    pub held: bool,
    /// Made by a `temp…` function: gone when the profile closes, and the
    /// only kind the `kill…` functions remove.
    pub temporary: bool,
    pub data: T,
}

/// A tree of items with lookup by id and by name.
#[derive(Debug, Clone)]
pub struct Store<T> {
    items: HashMap<ItemId, Item<T>>,
    roots: Vec<ItemId>,
    names: HashMap<String, Vec<ItemId>>,
    last_id: ItemId,
}

impl<T> Default for Store<T> {
    fn default() -> Self {
        Self {
            items: HashMap::new(),
            roots: Vec::new(),
            names: HashMap::new(),
            last_id: 0,
        }
    }
}

impl<T> Store<T> {
    pub fn new() -> Self {
        Self::default()
    }

    /// Adds an enabled item and returns its id. Without a name the item is
    /// named by its id, which is how scripts address temporary items.
    /// `None` when `parent` does not exist.
    pub fn add(&mut self, name: Option<&str>, parent: Option<ItemId>, temporary: bool, data: T) -> Option<ItemId> {
        if let Some(parent) = parent {
            if !self.items.contains_key(&parent) {
                return None;
            }
        }
        self.last_id += 1;
        let id = self.last_id;
        let name = name.map_or_else(|| id.to_string(), str::to_owned);
        match parent {
            Some(parent) => self.items.get_mut(&parent)?.children.push(id),
            None => self.roots.push(id),
        }
        self.names.entry(name.clone()).or_default().push(id);
        self.items.insert(
            id,
            Item {
                id,
                name,
                parent,
                children: Vec::new(),
                enabled: true,
                held: false,
                temporary,
                data,
            },
        );
        Some(id)
    }

    pub fn get(&self, id: ItemId) -> Option<&Item<T>> {
        self.items.get(&id)
    }

    pub fn get_mut(&mut self, id: ItemId) -> Option<&mut Item<T>> {
        self.items.get_mut(&id)
    }

    pub fn contains(&self, id: ItemId) -> bool {
        self.items.contains_key(&id)
    }

    pub fn len(&self) -> usize {
        self.items.len()
    }

    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    /// Top-level items in the order they run.
    pub fn roots(&self) -> &[ItemId] {
        &self.roots
    }

    /// Ids of the items called `name`, newest first (the order Mudlet's
    /// lookup table gives, so the newest of several is killed first).
    pub fn named(&self, name: &str) -> Vec<ItemId> {
        self.names
            .get(name)
            .map(|ids| ids.iter().rev().copied().collect())
            .unwrap_or_default()
    }

    /// The oldest item called `name`: the parent a `perm…` function means.
    pub fn first_named(&self, name: &str) -> Option<ItemId> {
        self.names.get(name)?.first().copied()
    }

    /// Removes an item and everything below it. Returns the removed items so
    /// that the caller can free what it keeps for them.
    pub fn remove(&mut self, id: ItemId) -> Vec<Item<T>> {
        let Some(parent) = self.items.get(&id).map(|item| item.parent) else {
            return Vec::new();
        };
        match parent {
            Some(parent) => {
                if let Some(parent) = self.items.get_mut(&parent) {
                    parent.children.retain(|child| *child != id);
                }
            }
            None => self.roots.retain(|root| *root != id),
        }
        let mut removed = Vec::new();
        let mut pending = vec![id];
        while let Some(id) = pending.pop() {
            let Some(item) = self.items.remove(&id) else {
                continue;
            };
            pending.extend(item.children.iter().copied());
            if let Some(ids) = self.names.get_mut(&item.name) {
                ids.retain(|other| *other != id);
                if ids.is_empty() {
                    self.names.remove(&item.name);
                }
            }
            removed.push(item);
        }
        removed
    }

    /// Mudlet: `ancestorsActive()`.
    pub fn ancestors_enabled(&self, id: ItemId) -> bool {
        let mut parent = self.items.get(&id).and_then(|item| item.parent);
        while let Some(id) = parent {
            match self.items.get(&id) {
                Some(item) if item.enabled => parent = item.parent,
                _ => return false,
            }
        }
        true
    }

    /// Whether the item takes part: it exists, is enabled and so is every
    /// group above it.
    pub fn is_live(&self, id: ItemId) -> bool {
        self.items.get(&id).is_some_and(|item| item.enabled) && self.ancestors_enabled(id)
    }

    /// Enables or disables every item called `name`; false when there is
    /// none. Returns the ids changed or confirmed.
    pub fn set_enabled_by_name(&mut self, name: &str, enabled: bool) -> Vec<ItemId> {
        let ids = self.named(name);
        for id in &ids {
            if let Some(item) = self.items.get_mut(id) {
                item.enabled = enabled;
                item.held = false;
            }
        }
        ids
    }

    /// The newest temporary top-level item called `name`: what a `kill…`
    /// function removes.
    pub fn killable(&self, name: &str) -> Option<ItemId> {
        self.named(name).into_iter().find(|id| {
            self.items
                .get(id)
                .is_some_and(|item| item.temporary && item.parent.is_none())
        })
    }

    pub fn ids(&self) -> impl Iterator<Item = ItemId> + '_ {
        self.items.keys().copied()
    }
}

/// PCRE2 UTF mode with Unicode character properties, shared by package
/// actions, named rules, temporary triggers and the Lua regex module.
#[derive(Debug, Clone)]
pub struct Regex {
    inner: pcre2::bytes::Regex,
}

thread_local! {
    static GAVE_UP: RefCell<GaveUp> = RefCell::default();
}

/// Patterns that PCRE2 stopped trying on a line, which then counts as no match.
#[derive(Default)]
struct GaveUp {
    known: HashSet<String>,
    new: Vec<String>,
}

fn gave_up(pattern: &str, reason: &str) {
    GAVE_UP.with_borrow_mut(|all| {
        if all.known.len() < 256 && all.known.insert(pattern.to_owned()) {
            let short: String = pattern.chars().take(200).collect();
            all.new.push(format!(
                "This pattern was given up on a line, so its trigger or alias did not run there: {short} ({reason})"
            ));
        }
    });
}

/// Messages about patterns that gave up since the last call, one for each pattern.
pub fn take_gave_up() -> Vec<String> {
    GAVE_UP.with_borrow_mut(|all| std::mem::take(&mut all.new))
}

pub type CaptureSpans = Vec<Option<(usize, usize)>>;

impl Regex {
    pub fn new(pattern: &str) -> Result<Self, String> {
        let inner = pcre2::bytes::RegexBuilder::new()
            .utf(true)
            .ucp(true)
            // Avoid revalidating the entire UTF-8 suffix on each /g step.
            .jit_if_available(true)
            .build(pattern)
            .map_err(|error| error.to_string())?;
        Ok(Self { inner })
    }

    pub fn as_str(&self) -> &str {
        self.inner.as_str()
    }

    pub fn capture_count(&self) -> usize {
        self.inner.captures_len()
    }

    pub fn names(&self) -> impl Iterator<Item = (&str, usize)> {
        self.inner
            .capture_names()
            .iter()
            .enumerate()
            .filter_map(|(i, name)| Some((name.as_deref()?, i)))
    }

    /// Byte ranges in the original subject, retaining lookbehind context.
    /// PCRE2's byte atom can split a scalar. Never slice a Rust string there.
    pub fn spans_at(&self, text: &str, from: usize) -> Result<Option<CaptureSpans>, String> {
        if !text.is_char_boundary(from) {
            return Err("invalid UTF-8 starting position".into());
        }
        // Most lines do not match. This needs no memory to say so.
        if self
            .inner
            .find_at(text.as_bytes(), from)
            .map_err(|e| e.to_string())?
            .is_none()
        {
            return Ok(None);
        }
        let mut locations = self.inner.capture_locations();
        if self
            .inner
            .captures_read_at(&mut locations, text.as_bytes(), from)
            .map_err(|e| e.to_string())?
            .is_none()
        {
            return Ok(None);
        }
        let spans: CaptureSpans = (0..locations.len()).map(|i| locations.get(i)).collect();
        if spans.iter().flatten().any(|&(a, b)| text.get(a..b).is_none()) {
            return Err("capture splits a UTF-8 character".into());
        }
        Ok(Some(spans))
    }

    /// Mudlet flattens repeated matches and takes named captures from the first.
    pub fn captures(&self, text: &str, all: bool) -> Option<Match> {
        let mut found = Match::default();
        let mut positions = Utf16Positions::new(text);
        let mut from = 0;
        let mut retry = None;
        let mut anchored = false;
        loop {
            // TTrigger and TAlias retry an empty match once before moving
            // over a character. PCRE2's Rust wrapper has no per-call flags.
            // Keep the original subject so lookbehind sees the same prefix.
            let spans = if anchored {
                let pattern = retry
                    .get_or_insert_with(|| Regex::new(&format!(r"(*NOTEMPTY_ATSTART)\G(?:{})", self.as_str())).ok());
                let next = pattern.as_ref().and_then(|re| re.spans_at(text, from).ok().flatten());
                anchored = false;
                let Some(hit) = next.filter(|s| s[0].is_some_and(|(a, b)| b > a && b > from)) else {
                    from += text[from..].chars().next()?.len_utf8();
                    continue;
                };
                hit
            } else {
                match self.spans_at(text, from) {
                    Ok(Some(hit)) => hit,
                    Ok(None) => break,
                    Err(reason) => {
                        gave_up(self.as_str(), &reason);
                        return None;
                    }
                }
            };
            let (start, end) = spans[0]?;
            if found.captures.is_empty() {
                for (name, index) in self.names() {
                    if let Some((a, b)) = spans[index] {
                        found.named.push((name.to_owned(), text[a..b].to_owned()));
                        found.named_indices.push((name.to_owned(), index));
                    }
                }
            }
            // PCRE2 exposes groups only through the last participating
            // group. Keep holes inside that range and delimit each /g hit.
            let count = spans.iter().rposition(Option::is_some)? + 1;
            found.ends.push(found.captures.len() + count);
            for group in spans.into_iter().take(count) {
                found.captures.push(match group {
                    Some((a, b)) if a < b => Capture {
                        text: text[a..b].to_owned(),
                        position: positions.at(a),
                    },
                    _ => Capture::empty(),
                });
            }
            if !all {
                break;
            }
            from = end;
            if start == end {
                if end == text.len() {
                    break;
                }
                anchored = true;
            }
        }
        (!found.captures.is_empty()).then_some(found)
    }
}

/// Byte offset to UTF-16 offset, for offsets asked in rising order mostly.
struct Utf16Positions<'a> {
    text: &'a str,
    byte: usize,
    units: i32,
}

impl<'a> Utf16Positions<'a> {
    fn new(text: &'a str) -> Self {
        Self {
            text,
            byte: 0,
            units: 0,
        }
    }

    fn at(&mut self, byte: usize) -> i32 {
        if byte < self.byte {
            self.byte = 0;
            self.units = 0;
        }
        self.units += self.text[self.byte..byte].encode_utf16().count() as i32;
        self.byte = byte;
        self.units
    }
}

/// One captured piece of text and where it starts in the line, in UTF-16
/// code units (Mudlet's column). An empty capture has position -1.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Capture {
    pub text: String,
    pub position: i32,
}

impl Capture {
    fn empty() -> Self {
        Self {
            text: String::new(),
            position: -1,
        }
    }
}

/// What a pattern found: the script's `matches` table.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Match {
    pub captures: Vec<Capture>,
    ends: Vec<usize>,
    /// Named groups, `matches.name` in a script.
    pub named: Vec<(String, String)>,
    /// Indices in captures, since equal text may occur at different positions.
    pub named_indices: Vec<(String, usize)>,
}

impl Match {
    pub fn groups(&self) -> impl Iterator<Item = &[Capture]> {
        let mut start = 0;
        let captures = &self.captures;
        let groups = self.ends.iter().map(move |&end| {
            let group = &captures[start..end];
            start = end;
            group
        });
        groups.chain(
            captures
                .chunks(1)
                .take(if self.ends.is_empty() { captures.len() } else { 0 }),
        )
    }
}

/// One way a trigger can match a line.
#[derive(Debug, Clone)]
pub enum Pattern {
    /// The text anywhere in the line.
    Substring(String),
    /// The line starts with the text.
    BeginOfLine(String),
    /// The line is the text.
    Exact(String),
    Regex(Regex),
    /// Wait this many additional non-empty lines in a multiline trigger.
    Spacer(u32),
    /// Host-evaluated predicate result for the current line. Like prompt
    /// matches, successful predicates contribute an empty capture table.
    LuaCondition(bool),
    /// ANSI 0..255, -1 ignores this channel and -2 means profile default.
    Color(i32, i32),
    /// The line is a prompt (as the server marked it).
    Prompt,
}

impl Pattern {
    /// Mudlet: `TTrigger::setRegexCodeList()` drops line feeds, then leaves
    /// out patterns with no text. They match nothing.
    pub fn is_blank(&self) -> bool {
        let text = match self {
            Self::Substring(text) | Self::BeginOfLine(text) | Self::Exact(text) => text,
            Self::Regex(regex) => regex.as_str(),
            _ => return false,
        };
        text.bytes().all(|b| b == b'\n')
    }
}

/// A line of game text as triggers see it.
#[derive(Debug, Clone, Copy)]
pub struct LineInput<'a> {
    /// Only differs for rows with unpaired UTF-16 units, omitted by
    /// Mudlet's UTF-8 converter when building the PCRE2 subject.
    pub regex_text: Option<&'a str>,
    pub text: &'a str,
    pub is_prompt: bool,
    /// Original styles, one per UTF-16 unit, before wrapping.
    pub style: Option<(&'a [crate::TChar], &'a crate::Palette)>,
}

fn color_runs(line: LineInput, fg: i32, bg: i32) -> Option<Vec<Capture>> {
    let (styles, palette) = line.style?;
    if fg == -1 && bg == -1 {
        return None;
    }
    let resolve = |number, default| match number {
        -2 => Some(Some(default)),
        -1 => Some(None),
        0..=15 => Some(Some(palette.ansi[number as usize])),
        16..=255 => Some(Some(crate::sgr::color_256(number as usize))),
        _ => None,
    };
    let fg = resolve(fg, palette.fg)?;
    let bg = resolve(bg, palette.bg)?;
    let mut hits: Vec<Capture> = Vec::new();
    let mut column = 0;
    let mut matching = false;
    // The terminal LF is part of the match subject but has no display cell.
    for ch in line.text.strip_suffix('\n').unwrap_or(line.text).chars() {
        let style = styles.get(column)?;
        if fg.is_none_or(|color| color == style.fg) && bg.is_none_or(|color| color == style.bg) {
            if !matching {
                hits.push(Capture {
                    text: String::new(),
                    position: column as i32,
                });
            }
            hits.last_mut().unwrap().text.push(ch);
            matching = true;
        } else {
            matching = false;
        }
        column += ch.len_utf16();
    }
    (!hits.is_empty()).then_some(hits)
}

#[derive(Debug, Clone, Default)]
pub struct Trigger {
    /// Any one of these fires the trigger. None with text makes a group.
    pub patterns: Vec<Pattern>,
    /// Mudlet: "match all" (`mPerlSlashGOption`).
    pub match_all: bool,
    /// How many more times it fires before it removes itself.
    pub expiry: Option<u32>,
    /// Sent to the game each time it fires.
    pub command: String,
}

impl Trigger {
    /// The patterns that count. Blank ones stay in the list, as saved files
    /// and the editor still show them.
    pub fn conditions(&self) -> impl Iterator<Item = &Pattern> {
        self.patterns.iter().filter(|pattern| !pattern.is_blank())
    }

    pub fn is_group(&self) -> bool {
        self.conditions().next().is_none()
    }

    /// The captures of the first pattern that matches the line.
    /// Mudlet: `TTrigger::match()` for a trigger that is not multi-line.
    pub fn matches(&self, line: LineInput) -> Option<Match> {
        // Mudlet: an empty line reaches no pattern, not even a prompt one.
        if line.text.is_empty() {
            return None;
        }
        self.patterns
            .iter()
            .find_map(|pattern| self.match_pattern(pattern, line))
    }

    /// With Mudlet's default zero line delta, all conditions of a root
    /// permanent trigger have to match on the same line.
    pub fn match_all_conditions(&self, line: LineInput) -> Option<Vec<Match>> {
        if line.text.is_empty() || self.is_group() {
            return None;
        }
        self.conditions()
            .enumerate()
            .map(|(index, pattern)| match pattern {
                Pattern::Spacer(0) if index > 0 => Some(Match::default()),
                _ => self.match_pattern(pattern, line),
            })
            .collect()
    }

    pub fn match_pattern(&self, pattern: &Pattern, line: LineInput) -> Option<Match> {
        if pattern.is_blank() {
            return None;
        }
        let text = line.text;
        let one = |needle: &str, position: i32| Capture {
            text: needle.to_owned(),
            position,
        };
        let captures = match pattern {
            Pattern::Substring(needle) => {
                let mut positions = Utf16Positions::new(text);
                let mut found = Vec::new();
                let mut from = 0;
                while let Some(at) = text[from..].find(needle.as_str()) {
                    let at = from + at;
                    found.push(one(needle, positions.at(at)));
                    if !self.match_all {
                        break;
                    }
                    // Mudlet looks again one UTF-16 unit on; one character on
                    // is the nearest that stays inside the text.
                    match text[at..].chars().next() {
                        Some(c) => from = at + c.len_utf8(),
                        None => break,
                    }
                }
                if found.is_empty() {
                    return None;
                }
                found
            }
            Pattern::BeginOfLine(needle) => {
                if !text.starts_with(needle.as_str()) {
                    return None;
                }
                vec![one(needle, 0)]
            }
            Pattern::Exact(needle) => {
                if text.strip_suffix('\n').unwrap_or(text) != needle {
                    return None;
                }
                vec![one(needle, 0)]
            }
            Pattern::Regex(regex) => return regex.captures(line.regex_text.unwrap_or(text), self.match_all),
            Pattern::Color(fg, bg) => color_runs(line, *fg, *bg)?,
            Pattern::LuaCondition(true) => Vec::new(),
            Pattern::Spacer(_) | Pattern::LuaCondition(false) => return None,
            Pattern::Prompt => {
                if !line.is_prompt {
                    return None;
                }
                Vec::new()
            }
        };
        Some(Match {
            ends: Vec::new(),
            captures,
            named: Vec::new(),
            named_indices: Vec::new(),
        })
    }
}

pub type Triggers = Store<Trigger>;

/// Mudlet: the end of `TTrigger::match()`: a trigger with an expiry count
/// that fired, and whose script did not ask to stay, counts down and is
/// removed at zero. Returns the removed items.
pub fn trigger_fired(triggers: &mut Triggers, id: ItemId, keep: bool) -> Vec<Item<Trigger>> {
    let Some(item) = triggers.get_mut(id) else {
        return Vec::new();
    };
    let Some(left) = item.data.expiry.as_mut() else {
        return Vec::new();
    };
    if keep {
        return Vec::new();
    }
    *left = left.saturating_sub(1);
    if *left > 0 {
        return Vec::new();
    }
    triggers.remove(id)
}

#[derive(Debug, Clone, Default)]
pub struct Alias {
    /// None makes a group.
    pub regex: Option<Regex>,
    /// Sent to the game each time it matches.
    pub command: String,
}

impl Alias {
    /// Mudlet: `TAlias::match()`: every match of the pattern in the typed
    /// command adds its captures.
    pub fn matches(&self, command: &str) -> Option<Match> {
        self.regex.as_ref()?.captures(command, true)
    }
}

pub type Aliases = Store<Alias>;

#[derive(Debug, Clone, Default)]
pub struct Timer {
    pub interval: Duration,
    /// A parent stopped this timer. Its requested enabled state survives
    /// for the next group start, but its own active switch is down.
    pub suspended: bool,
    /// MUSHclient's initial advance, independent of Mudlet parent timers.
    first_advance: Duration,
    /// Local milliseconds since midnight, plus the pending absolute deadline.
    /// Only the local time is persisted.
    local_time: Option<u64>,
    target_ms: Option<i64>,
    /// A non-repeating timer is disabled on firing, or removed if temporary.
    pub repeating: bool,
    /// Sent to the game each time it fires.
    pub command: String,
    /// Holds other timers and never fires itself.
    pub group: bool,
    /// When it fires next; None while stopped.
    due: Option<Duration>,
}

impl Timer {
    pub fn new(interval: Duration, repeating: bool) -> Self {
        Self {
            interval,
            suspended: false,
            first_advance: Duration::ZERO,
            local_time: None,
            target_ms: None,
            repeating,
            command: String::new(),
            group: false,
            due: None,
        }
    }

    /// Run at the next occurrence of a local clock time, optionally every day.
    pub fn at_local(at: u64, once: bool) -> Option<Self> {
        (at < 86_400_000).then(|| Self {
            local_time: Some(at),
            ..Self::new(Duration::ZERO, !once)
        })
    }

    pub fn local_time(&self) -> Option<u64> {
        self.local_time
    }

    fn schedule(&mut self, now: Duration) {
        if let Some(at) = self.local_time {
            self.schedule_local(now, &calendar::now(), at);
        } else {
            self.due = Some(now + self.first_delay());
        }
    }

    fn schedule_local(&mut self, now: Duration, wall: &jiff::ZonedDateTime, at: u64) {
        self.target_ms = calendar::next(wall, at);
        self.due = self
            .target_ms
            .map(|target| now + Duration::from_millis((target - wall.timestamp().as_millisecond()) as u64));
    }

    pub fn staggered(interval: Duration, advance: Duration) -> Option<Self> {
        (!advance.is_zero() && advance < interval).then(|| Self {
            first_advance: advance,
            ..Self::new(interval, true)
        })
    }

    pub fn first_advance(&self) -> Duration {
        self.first_advance
    }

    fn first_delay(&self) -> Duration {
        self.interval.saturating_sub(self.first_advance)
    }

    pub fn group() -> Self {
        Self {
            group: true,
            ..Self::default()
        }
    }

    pub fn due(&self) -> Option<Duration> {
        self.due
    }
}

/// Timers on a clock the caller owns: every method that needs the time takes
/// `now`, measured from any fixed start. Nothing here sleeps or spawns; the
/// host asks [`Timers::next_due`] how long it may wait and then calls
/// [`Timers::due`].
#[derive(Debug, Clone, Default)]
pub struct Timers {
    pub store: Store<Timer>,
}

impl Timers {
    pub fn new() -> Self {
        Self::default()
    }

    /// Adds a timer and starts it.
    pub fn add(
        &mut self,
        name: Option<&str>,
        parent: Option<ItemId>,
        temporary: bool,
        timer: Timer,
        now: Duration,
    ) -> Option<ItemId> {
        let id = self.store.add(name, parent, temporary, timer)?;
        self.start(id, now);
        Some(id)
    }

    fn is_offset(&self, id: ItemId) -> bool {
        self.store
            .get(id)
            .and_then(|item| item.parent)
            .and_then(|parent| self.store.get(parent))
            .is_some_and(|parent| !parent.data.group)
    }

    /// Starting a group restarts its enabled descendants from this instant.
    /// Disabled children retain their own settings.
    pub fn start(&mut self, id: ItemId, now: Duration) {
        let offset = self.is_offset(id);
        let Some(root) = self.store.get_mut(id) else { return };
        // A zero delay is meaningful for offsets and temporary timers.
        // A repeating permanent timer without a parent firing to gate it
        // would otherwise spin continuously.
        if !root.temporary
            && !root.data.group
            && !offset
            && root.data.repeating
            && root.data.local_time.is_none()
            && root.data.interval.is_zero()
        {
            root.enabled = false;
            root.data.due = None;
            return;
        }
        root.enabled = true;
        root.held = false;
        root.data.suspended = false;
        // An enabled offset waits for its parent to fire.
        if offset {
            return;
        }
        if !root.data.group {
            root.data.schedule(now);
            return;
        }
        let mut waiting = root.children.clone();
        while let Some(child) = waiting.pop() {
            let Some(item) = self.store.get_mut(child).filter(|item| item.enabled) else {
                continue;
            };
            item.data.suspended = false;
            if item.data.group {
                waiting.extend_from_slice(&item.children);
            } else {
                item.data.schedule(now);
            }
        }
    }

    /// Mudlet's explicit enableTimer also starts a scripted offset once.
    /// Loading the same definition or enabling its folder only marks it ready.
    pub fn enable_scripted(&mut self, id: ItemId, now: Duration) {
        self.start(id, now);
        if self.is_offset(id) && self.store.is_live(id) {
            if let Some(item) = self.store.get_mut(id) {
                item.data.due = Some(now + item.data.interval);
            }
        }
    }

    pub fn stop(&mut self, id: ItemId) {
        let Some(root) = self.store.get_mut(id) else { return };
        root.enabled = false;
        root.held = false;
        root.data.due = None;
        let group = root.data.group;
        // Cancel armed offsets while preserving each child's enabled flag.
        let mut waiting = root.children.clone();
        while let Some(child) = waiting.pop() {
            if let Some(item) = self.store.get_mut(child) {
                item.data.due = None;
                item.data.suspended |= group;
                waiting.extend_from_slice(&item.children);
            }
        }
    }

    /// Call immediately before executing a due timer's command and script.
    /// Each parent firing starts a fresh delay for its enabled offset timers.
    /// Returns true when a permanent one-shot was disarmed. Do this before
    /// invoking Lua so even a failing callback consumes the firing, and an
    /// explicit enableTimer in the callback can schedule another one.
    pub fn arm_offsets(&mut self, id: ItemId, now: Duration) -> bool {
        let offset = self.is_offset(id);
        let Some(root) = self.store.get_mut(id) else {
            return false;
        };
        if root.temporary || root.data.group {
            return false;
        }
        if !root.data.repeating {
            root.enabled = false;
            root.data.due = None;
            return true;
        }
        if offset {
            root.data.due = None;
        }
        for child in root.children.clone() {
            if let Some(item) = self.store.get_mut(child).filter(|t| t.enabled && !t.data.group) {
                item.data.due = Some(now + item.data.interval);
            }
        }
        false
    }

    /// Reconcile clock timers after sleep or a system clock adjustment. Leave
    /// the monotonic interval timers alone, including offsets from a parent.
    pub fn sync_local_clock(&mut self, now: Duration) {
        self.sync_wall(now, || jiff::Timestamp::now().as_millisecond());
    }

    fn sync_wall(&mut self, now: Duration, mut read_ms: impl FnMut() -> i64) {
        let mut wall = None;
        for item in self.store.items.values_mut() {
            if let (Some(target), Some(due)) = (item.data.target_ms, &mut item.data.due) {
                let current = *wall.get_or_insert_with(&mut read_ms);
                let left = target.saturating_sub(current);
                *due = if left <= 0 {
                    (*due).min(now)
                } else {
                    now + Duration::from_millis(left as u64)
                };
            }
        }
    }

    /// Limit the sleep between clock checks without polling interval-only profiles.
    pub fn next_wait(&self, now: Duration) -> Option<Duration> {
        let wait = self.next_due()?.saturating_sub(now);
        let limit = Duration::from_secs(1);
        if wait > limit
            && self
                .store
                .items
                .values()
                .any(|i| i.data.local_time.is_some() && i.data.due.is_some() && self.store.is_live(i.id))
        {
            Some(limit)
        } else {
            Some(wait)
        }
    }

    /// The earliest time a live timer fires.
    pub fn next_due(&self) -> Option<Duration> {
        self.store
            .ids()
            .filter(|id| self.store.is_live(*id))
            .filter_map(|id| self.store.get(id)?.data.due)
            .min()
    }

    /// The live timers whose time has come, earliest first (ties: oldest
    /// first). Call [`Timers::arm_offsets`] before the action and
    /// [`Timers::fired`] when it has run.
    pub fn due(&self, now: Duration) -> Vec<ItemId> {
        let mut due: Vec<(Duration, ItemId)> = self
            .store
            .ids()
            .filter(|id| self.store.is_live(*id))
            .filter_map(|id| Some((self.store.get(id)?.data.due?, id)))
            .filter(|(at, _)| *at <= now)
            .collect();
        due.sort_unstable();
        due.into_iter().map(|(_, id)| id).collect()
    }

    /// Books a firing: a temporary one-shot timer is removed (and returned),
    /// periodic timers are set for their next interval. A timer that is late by
    /// more than an interval does not fire once per missed interval.
    pub fn fired(&mut self, id: ItemId, now: Duration) -> Vec<Item<Timer>> {
        let Some(item) = self.store.get_mut(id) else {
            return Vec::new();
        };
        if item.temporary && !item.data.repeating {
            return self.store.remove(id);
        }
        // An action may have restarted itself or its parent group. Keep
        // that fresh deadline instead of adding a second interval to it.
        if let Some(due) = item.data.due.filter(|due| *due <= now) {
            if item.data.local_time.is_some() {
                item.data.schedule(now);
                return Vec::new();
            }
            let next = due + item.data.interval;
            item.data.due = Some(if next > now {
                next
            } else if !item.data.first_advance.is_zero() && !item.data.interval.is_zero() {
                // Keep staggered timers apart even if several periods were missed.
                let late = (now - due).as_nanos() % item.data.interval.as_nanos();
                let remainder = Duration::new((late / 1_000_000_000) as u64, (late % 1_000_000_000) as u32);
                now + (item.data.interval - remainder)
            } else {
                now + item.data.interval
            });
        }
        Vec::new()
    }

    /// Time left until the timer fires; None when it is stopped or unknown.
    pub fn remaining(&self, id: ItemId, now: Duration) -> Option<Duration> {
        if !self.store.is_live(id) {
            return None;
        }
        Some(self.store.get(id)?.data.due?.saturating_sub(now))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clock_timers_are_scheduled_from_the_wall_clock() {
        // A fixed zone and instant: 23:59:58 at +05:30, two seconds before midnight.
        let zone = jiff::tz::TimeZone::fixed(jiff::tz::Offset::from_seconds(19_800).unwrap());
        let stamp: jiff::Timestamp = "2028-02-28T23:59:58+05:30".parse().unwrap();
        let wall = stamp.to_zoned_datetime(zone);
        let start = Duration::from_secs(5);
        let mut midnight = Timer::at_local(0, true).unwrap();
        midnight.schedule_local(start, &wall, 0);
        assert_eq!(midnight.target_ms, Some(stamp.as_millisecond() + 2_000));
        assert_eq!(midnight.due, Some(start + Duration::from_secs(2)));
        // The same clock time has just passed: the next one is a day away.
        let mut passed = Timer::at_local(86_397_000, true).unwrap();
        passed.schedule_local(start, &wall, 86_397_000);
        assert_eq!(passed.due, Some(start + Duration::from_secs(86_399)));

        // Adding a clock timer schedules it from the host clock. The host zone
        // and date are unknown here, so only the bounds are checked: a day,
        // plus the hour a clock change can add.
        let mut timers = Timers::new();
        let before = calendar::now().timestamp().as_millisecond();
        let id = timers
            .add(None, None, false, Timer::at_local(0, true).unwrap(), start)
            .unwrap();
        let after = calendar::now().timestamp().as_millisecond();
        let target = timers.store.get(id).unwrap().data.target_ms.unwrap();
        assert!(target > before && target <= after + 90_000_000, "{target}");
        let due = timers.store.get(id).unwrap().data.due.unwrap();
        let wait = (due - start).as_millis() as i64;
        assert!(wait <= target - before && wait >= target - after, "{wait}");
    }

    #[test]
    fn wall_clock_adjustment_leaves_interval_timers_on_the_monotonic_clock() {
        let mut timers = Timers::new();
        let start = Duration::from_secs(5);
        let interval = Duration::from_secs(30);
        let regular = timers
            .add(None, None, false, Timer::new(interval, true), start)
            .unwrap();
        timers.sync_wall(start, || panic!("interval timers do not read the clock"));
        assert_eq!(timers.next_wait(start), Some(interval));
        // Start from a fixed midnight due in two seconds. No dependency
        // on the host time zone or the current date during this test.
        let target = 1_767_225_600_000_i64;
        let mut clock = Timer::at_local(0, true).unwrap();
        clock.target_ms = Some(target);
        clock.due = Some(start + Duration::from_secs(2));
        let once = timers.store.add(None, None, false, clock).unwrap();
        timers.sync_wall(start, || target - 2_000);
        assert_eq!(timers.next_wait(start), Some(Duration::from_secs(1)));
        let now = start + Duration::from_secs(3);
        timers.sync_wall(now, || target - 500);
        assert!(timers.due(now).is_empty());
        assert_eq!(timers.next_wait(now), Some(Duration::from_millis(500)));
        timers.sync_wall(now, || target + 86_400_000);
        assert_eq!(timers.due(now), vec![once]);
        assert!(timers.arm_offsets(once, now));
        timers.fired(once, now);
        timers.sync_wall(now, || panic!("one-shot already fired"));
        assert_eq!(timers.remaining(regular, now), Some(Duration::from_secs(27)));
        assert!(timers.due(now).is_empty());
    }

    #[test]
    fn daily_timer_reschedules_by_calendar_after_dispatch() {
        let mut timers = Timers::new();
        let now = Duration::from_secs(10);
        let daily = timers
            .add(None, None, false, Timer::at_local(0, false).unwrap(), now)
            .unwrap();
        timers.store.get_mut(daily).unwrap().data.target_ms = Some(0);
        timers.sync_local_clock(now);
        assert_eq!(timers.due(now), vec![daily]);
        assert!(!timers.arm_offsets(daily, now));
        timers.fired(daily, now);
        assert!(timers.remaining(daily, now).unwrap() > Duration::ZERO);
        assert!(timers.due(now).is_empty());
    }

    fn texts(found: &Match) -> Vec<&str> {
        found.captures.iter().map(|capture| capture.text.as_str()).collect()
    }

    fn line(text: &str) -> LineInput<'_> {
        LineInput {
            regex_text: None,
            text,
            is_prompt: false,
            style: None,
        }
    }

    #[test]
    fn ids_count_up_and_names_default_to_the_id() {
        let mut store: Store<()> = Store::new();
        let a = store.add(None, None, true, ()).unwrap();
        let b = store.add(Some("named"), None, false, ()).unwrap();
        assert_eq!((a, b), (1, 2));
        assert_eq!(store.named("1"), vec![1]);
        assert_eq!(store.named("named"), vec![2]);
        assert_eq!(store.add(None, Some(99), true, ()), None);
        // A refused item uses up no id.
        assert_eq!(store.add(None, None, true, ()), Some(3));
    }

    #[test]
    fn same_name_is_looked_up_newest_first() {
        let mut store: Store<()> = Store::new();
        let old = store.add(Some("x"), None, true, ()).unwrap();
        let new = store.add(Some("x"), None, true, ()).unwrap();
        assert_eq!(store.named("x"), vec![new, old]);
        assert_eq!(store.first_named("x"), Some(old));
        assert_eq!(store.killable("x"), Some(new));
    }

    #[test]
    fn kill_takes_only_temporary_top_level_items() {
        let mut store: Store<()> = Store::new();
        let group = store.add(Some("group"), None, false, ()).unwrap();
        store.add(Some("child"), Some(group), true, ()).unwrap();
        assert_eq!(store.killable("group"), None);
        assert_eq!(store.killable("child"), None);
    }

    #[test]
    fn removing_a_group_removes_what_is_in_it() {
        let mut store: Store<()> = Store::new();
        let group = store.add(Some("group"), None, false, ()).unwrap();
        let child = store.add(Some("child"), Some(group), false, ()).unwrap();
        let grandchild = store.add(Some("deep"), Some(child), false, ()).unwrap();
        let other = store.add(Some("other"), None, false, ()).unwrap();
        let removed = store.remove(group);
        assert_eq!(removed.len(), 3);
        assert!(!store.contains(grandchild));
        assert!(store.named("deep").is_empty());
        assert_eq!(store.roots(), &[other]);
        assert!(store.remove(group).is_empty());
    }

    #[test]
    fn a_disabled_group_switches_off_what_is_in_it() {
        let mut store: Store<()> = Store::new();
        let group = store.add(Some("group"), None, false, ()).unwrap();
        let child = store.add(Some("child"), Some(group), false, ()).unwrap();
        assert!(store.is_live(child));
        assert_eq!(store.set_enabled_by_name("group", false), vec![group]);
        assert!(!store.is_live(child));
        // The child itself still says enabled.
        assert!(store.get(child).unwrap().enabled);
        assert!(store.set_enabled_by_name("nobody", false).is_empty());
    }

    #[test]
    fn regex_captures_groups_and_utf16_positions() {
        let regex = Regex::new(r"(\w+) hits (?<target>\w+)").unwrap();
        let found = regex.captures("★ Bob hits Ann hard", false).unwrap();
        assert_eq!(texts(&found), ["Bob hits Ann", "Bob", "Ann"]);
        assert_eq!(found.captures[0].position, 2);
        assert_eq!(found.captures[2].position, 11);
        assert_eq!(found.named, [("target".to_owned(), "Ann".to_owned())]);
        // Outside the basic plane a character is two UTF-16 units.
        let found = Regex::new("b").unwrap().captures("😀b", false).unwrap();
        assert_eq!(found.captures[0].position, 2);
    }

    #[test]
    fn regex_empty_group_has_position_minus_one() {
        let found = Regex::new(r"a(x?)b").unwrap().captures("ab", false).unwrap();
        assert_eq!(found.captures[1], Capture::empty());
        let found = Regex::new(r"a(x)?b").unwrap().captures("ab", false).unwrap();
        assert_eq!(found.captures.len(), 1);
        let hits = Regex::new(r"(q)(z)?").unwrap().captures("qqz", true).unwrap();
        assert_eq!(texts(&hits), ["q", "q", "qz", "q", "z"]);
        assert_eq!(hits.groups().map(<[_]>::len).collect::<Vec<_>>(), [2, 3]);
    }

    #[test]
    fn regex_match_all_lists_every_match() {
        let regex = Regex::new(r"(\d)").unwrap();
        assert_eq!(texts(&regex.captures("1 2 3", false).unwrap()), ["1", "1"]);
        assert_eq!(
            texts(&regex.captures("1 2 3", true).unwrap()),
            ["1", "1", "2", "2", "3", "3"]
        );
    }

    #[test]
    fn regex_match_all_ends_on_empty_matches() {
        let found = Regex::new("x*").unwrap().captures("aé", true).unwrap();
        // Before a, before é, at the end.
        assert_eq!(found.captures.len(), 3);
    }

    #[test]
    fn match_all_retries_nonempty_alternatives_at_the_same_offset() {
        let regex = Regex::new(r"(|(?<=é)word)").unwrap();
        let found = regex.captures("éword", true).unwrap();
        assert_eq!(texts(&found), ["", "", "", "", "word", "word", "", ""]);
        assert_eq!(found.captures[4].position, 1);
    }

    #[test]
    fn regex_supports_lookaround_and_backreferences() {
        assert!(Regex::new(r"(\w)\1").unwrap().captures("book", false).is_some());
        assert!(Regex::new(r"foo(?!bar)").unwrap().captures("foobar", false).is_none());
        assert!(Regex::new("(").is_err());
    }

    #[test]
    fn trigger_patterns() {
        let with = |pattern| Trigger {
            patterns: vec![pattern],
            ..Trigger::default()
        };
        let substring = with(Pattern::Substring("hit".into()));
        let found = substring.matches(line("You hit it")).unwrap();
        assert_eq!(
            found.captures,
            [Capture {
                text: "hit".into(),
                position: 4
            }]
        );
        assert!(substring.matches(line("You miss")).is_none());

        let begin = with(Pattern::BeginOfLine("You".into()));
        assert!(begin.matches(line("You hit")).is_some());
        assert!(begin.matches(line("So You hit")).is_none());

        let exact = with(Pattern::Exact("Done.".into()));
        assert!(exact.matches(line("Done.")).is_some());
        assert!(exact.matches(line("Done.\n")).is_some());
        assert!(exact.matches(line("Done. ")).is_none());

        let prompt = with(Pattern::Prompt);
        assert!(prompt.matches(line("hp>")).is_none());
        let found = prompt
            .matches(LineInput {
                regex_text: None,
                style: None,
                text: "hp>",
                is_prompt: true,
            })
            .unwrap();
        assert!(found.captures.is_empty());
        // An empty line reaches no pattern.
        assert!(prompt
            .matches(LineInput {
                regex_text: None,
                style: None,
                text: "",
                is_prompt: true
            })
            .is_none());
    }

    #[test]
    fn blank_patterns_match_nothing_and_leave_the_others_alone() {
        let with = |pattern| Trigger {
            patterns: vec![pattern],
            ..Trigger::default()
        };
        let blanks = || {
            vec![
                Pattern::Substring(String::new()),
                Pattern::BeginOfLine(String::new()),
                Pattern::Exact(String::new()),
                Pattern::Exact("\n".into()),
                Pattern::Regex(Regex::new("").unwrap()),
            ]
        };
        for pattern in blanks() {
            let trigger = with(pattern);
            for text in ["rain", "", "\n"] {
                assert!(trigger.matches(line(text)).is_none(), "{:?} {text:?}", trigger.patterns);
                assert!(trigger.match_all_conditions(line(text)).is_none());
            }
            // Children get the line, as they do under a folder.
            assert!(trigger.is_group());
        }
        let mut trigger = Trigger {
            patterns: blanks(),
            ..Trigger::default()
        };
        trigger.patterns.push(Pattern::Substring("rain".into()));
        assert!(!trigger.is_group());
        assert!(trigger.matches(line("sun")).is_none());
        assert_eq!(trigger.matches(line("rain")).unwrap().captures[0].text, "rain");
        assert_eq!(trigger.match_all_conditions(line("rain")).unwrap().len(), 1);
        // This one asks for blank lines and still gets them.
        assert!(with(Pattern::Regex(Regex::new("^$").unwrap()))
            .matches(line("\n"))
            .is_some());
        assert!(with(Pattern::Spacer(0)).conditions().next().is_some());
        assert!(with(Pattern::LuaCondition(true)).matches(line("x")).is_some());
    }

    #[test]
    fn trigger_first_matching_pattern_wins_and_match_all_repeats() {
        let mut trigger = Trigger {
            patterns: vec![Pattern::Substring("zz".into()), Pattern::Substring("a".into())],
            ..Trigger::default()
        };
        assert_eq!(trigger.matches(line("banana")).unwrap().captures.len(), 1);
        trigger.match_all = true;
        let found = trigger.matches(line("banana")).unwrap();
        assert_eq!(found.captures.iter().map(|c| c.position).collect::<Vec<_>>(), [1, 3, 5]);
        assert!(Trigger::default().is_group());
        assert!(Trigger::default().matches(line("x")).is_none());
    }

    #[test]
    fn trigger_expiry_counts_down_unless_kept() {
        let mut triggers = Triggers::new();
        let trigger = Trigger {
            patterns: vec![Pattern::Prompt],
            expiry: Some(2),
            ..Trigger::default()
        };
        let id = triggers.add(None, None, true, trigger).unwrap();
        assert!(trigger_fired(&mut triggers, id, true).is_empty());
        assert!(trigger_fired(&mut triggers, id, false).is_empty());
        assert!(triggers.contains(id));
        assert_eq!(trigger_fired(&mut triggers, id, false).len(), 1);
        assert!(!triggers.contains(id));

        let forever = triggers.add(None, None, true, Trigger::default()).unwrap();
        assert!(trigger_fired(&mut triggers, forever, false).is_empty());
        assert!(triggers.contains(forever));
    }

    #[test]
    fn alias_collects_every_match() {
        let alias = Alias {
            regex: Some(Regex::new(r"^go (\w+)$").unwrap()),
            command: String::new(),
        };
        assert_eq!(texts(&alias.matches("go north").unwrap()), ["go north", "north"]);
        assert!(alias.matches("run north").is_none());
        assert!(Alias::default().matches("anything").is_none());
    }

    const fn ms(n: u64) -> Duration {
        Duration::from_millis(n)
    }

    #[test]
    fn one_shot_timer_fires_once_and_is_removed() {
        let mut timers = Timers::new();
        let id = timers
            .add(None, None, true, Timer::new(ms(500), false), ms(1000))
            .unwrap();
        assert_eq!(timers.next_due(), Some(ms(1500)));
        assert!(timers.due(ms(1499)).is_empty());
        assert_eq!(timers.due(ms(1500)), vec![id]);
        assert_eq!(timers.remaining(id, ms(1200)), Some(ms(300)));
        assert_eq!(timers.fired(id, ms(1500)).len(), 1);
        assert!(timers.due(ms(9000)).is_empty());
        assert_eq!(timers.next_due(), None);
    }

    #[test]
    fn repeating_timer_keeps_its_rhythm_and_skips_missed_turns() {
        let mut timers = Timers::new();
        let id = timers.add(None, None, true, Timer::new(ms(100), true), ms(0)).unwrap();
        // Fired 10 ms late: the next turn stays on the 100 ms grid.
        assert!(timers.fired(id, ms(110)).is_empty());
        assert_eq!(timers.next_due(), Some(ms(200)));
        // Far behind: one firing, then a whole interval from now.
        assert!(timers.fired(id, ms(1000)).is_empty());
        assert_eq!(timers.next_due(), Some(ms(1100)));
    }

    #[test]
    fn timers_fire_in_time_order_and_stopped_ones_do_not() {
        let mut timers = Timers::new();
        let slow = timers.add(None, None, true, Timer::new(ms(300), false), ms(0)).unwrap();
        let fast = timers.add(None, None, true, Timer::new(ms(100), false), ms(0)).unwrap();
        let stopped = timers.add(None, None, true, Timer::new(ms(50), false), ms(0)).unwrap();
        timers.stop(stopped);
        assert_eq!(timers.due(ms(1000)), vec![fast, slow]);
        assert_eq!(timers.remaining(stopped, ms(0)), None);
        timers.start(stopped, ms(1000));
        assert_eq!(timers.due(ms(1000)), vec![fast, slow]);
        assert_eq!(timers.due(ms(1050)), vec![fast, slow, stopped]);
    }

    #[test]
    fn offsets_chain_once_and_parent_stop_cancels_pending_deadlines() {
        let mut timers = Timers::new();
        let base = timers
            .add(Some("base"), None, false, Timer::new(ms(100), true), ms(0))
            .unwrap();
        let first = timers
            .add(Some("first"), Some(base), false, Timer::new(ms(20), true), ms(0))
            .unwrap();
        let second = timers
            .add(Some("second"), Some(first), false, Timer::new(ms(10), true), ms(0))
            .unwrap();
        for (time, id) in [(100, base), (120, first), (130, second), (200, base)] {
            assert_eq!(timers.next_due(), Some(ms(time)));
            assert_eq!(timers.due(ms(time)), vec![id]);
            timers.arm_offsets(id, ms(time));
            timers.fired(id, ms(time));
        }
        assert_eq!(timers.next_due(), Some(ms(220)));
        timers.stop(base);
        timers.start(base, ms(210));
        assert_eq!(timers.next_due(), Some(ms(310)));
        timers.arm_offsets(base, ms(310));
        timers.fired(base, ms(310));
        assert_eq!(timers.next_due(), Some(ms(330)));
    }

    #[test]
    fn offset_delay_restarts_each_parent_firing_unless_disabled() {
        let mut timers = Timers::new();
        let base = timers
            .add(Some("base"), None, false, Timer::new(ms(100), true), ms(0))
            .unwrap();
        let child = timers
            .add(Some("child"), Some(base), false, Timer::new(ms(150), true), ms(0))
            .unwrap();
        for time in [100, 200] {
            timers.arm_offsets(base, ms(time));
            timers.fired(base, ms(time));
            assert_eq!(timers.remaining(child, ms(time)), Some(ms(150)));
        }
        timers.stop(child);
        timers.arm_offsets(base, ms(300));
        timers.fired(base, ms(300));
        timers.start(child, ms(301));
        assert_eq!(timers.remaining(child, ms(301)), None);
    }

    #[test]
    fn callback_restart_keeps_its_new_deadline() {
        let mut timers = Timers::new();
        let id = timers
            .add(Some("tick"), None, false, Timer::new(ms(10), true), ms(0))
            .unwrap();
        assert_eq!(timers.due(ms(10)), vec![id]);
        timers.start(id, ms(11));
        timers.fired(id, ms(10));
        assert_eq!(timers.next_due(), Some(ms(21)));
    }

    #[test]
    fn pcre_recursion_contiguous_matches_and_utf8_boundaries() {
        let balanced = Regex::new(r"\((?:[^()]++|(?R))*\)").unwrap();
        assert_eq!(texts(&balanced.captures("船 (a(b)c)", false).unwrap()), ["(a(b)c)"]);
        let re = Regex::new(r"\G\w+[,]?").unwrap();
        assert_eq!(texts(&re.captures("海,é, two", true).unwrap()), ["海,", "é,"]);
        let re = Regex::new(r"foo\Kbar").unwrap();
        assert_eq!(re.captures("😀foobar", false).unwrap().captures[0].position, 5);
        assert!(Regex::new(r"\C").unwrap().captures("船", true).is_none());
        assert!(Regex::new(".").unwrap().spans_at("船", 1).is_err());
        take_gave_up();
    }

    #[test]
    fn a_pattern_that_gives_up_is_reported_once() {
        take_gave_up();
        let slow = Regex::new(r"^(?:(?:a+)+\d|.*OK)").unwrap();
        assert!(slow.captures("aaaa OK", false).is_some());
        assert!(slow.captures("no", false).is_none());
        assert!(take_gave_up().is_empty());
        let line = format!("{} OK", "a".repeat(40));
        assert!(slow.captures(&line, false).is_none());
        let told = take_gave_up();
        assert!(told.len() == 1 && told[0].contains(slow.as_str()), "{told:?}");
        assert!(slow.captures(&line, false).is_none());
        assert!(take_gave_up().is_empty());
    }

    #[test]
    fn timer_in_a_disabled_group_does_not_fire() {
        let mut timers = Timers::new();
        let group = timers.add(Some("group"), None, false, Timer::group(), ms(0)).unwrap();
        assert!(timers.due(ms(10)).is_empty());
        let id = timers
            .add(Some("tick"), Some(group), false, Timer::new(ms(10), true), ms(0))
            .unwrap();
        assert_eq!(timers.due(ms(10)), vec![id]);
        timers.stop(group);
        assert!(timers.due(ms(10)).is_empty());
        assert_eq!(timers.next_due(), None);
        assert_eq!(timers.remaining(id, ms(10)), None);
        timers.start(group, ms(10));
        assert!(timers.due(ms(10)).is_empty());
        assert_eq!(timers.remaining(id, ms(10)), Some(ms(10)));
        assert_eq!(timers.due(ms(20)), vec![id]);
        timers.stop(id);
        timers.stop(group);
        timers.start(group, ms(20));
        assert_eq!(timers.next_due(), None);
    }
}
