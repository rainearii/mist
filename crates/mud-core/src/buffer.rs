// Ported from Mudlet src/TBuffer.h and src/TBuffer.cpp (class TBuffer: line
// storage, appending and editing) at e78d575.
// Copyright (C) 2008-2013 by Heiko Koehn, 2014-2025 by Stephen Lyons and
// other Mudlet authors. GPL-2.0-or-later upstream; this port GPL-3.0-or-later.

use std::borrow::Cow;
use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, OnceLock};

use crate::parser::ParserState;
use crate::sgr::SgrState;
use crate::tchar::{Attr, Color, Palette, TChar};

/// Line time: the line has no timestamp (yet).
pub const NO_TIMESTAMP: i64 = -1;
/// Line time: the line is the continuation of a wrapped line.
pub const WRAPPED_TIMESTAMP: i64 = -2;
pub const MAX_CHARACTERS_PER_ECHO: usize = 1_000_000;
pub const DEFAULT_LINES_LIMIT: usize = 10_000;
pub const DEFAULT_BATCH_DELETE_SIZE: usize = 1_000;
pub const MAX_LINES_LIMIT: usize = 10_000_000;
/// A row can hold any number of characters without a width, so the number of
/// rows alone does not bound the memory: a buffer keeps this many characters
/// or `UNITS_PER_LINE` for each line of its limit, whichever is more.
const MIN_UNITS_LIMIT: usize = 4_000_000;
const UNITS_PER_LINE: usize = 256;
/// More than a screen shows.
const UNPACKED_ROWS: usize = 400;
/// "Do not wrap": Mudlet's default `mWrapAt`.
pub const NO_WRAP: i32 = 99_999_999;

/// A position in the buffer: `x` is a UTF-16 column, `y` a line number.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Point {
    pub x: i32,
    pub y: i32,
}

impl Point {
    pub const fn new(x: i32, y: i32) -> Point {
        Point { x, y }
    }
}

/// A row holds runs of equal cells, which take little time and memory. Reading
/// the cells makes them; rows far above the newest one give them up again.
/// Snapshots for triggers share both until an editor writes to them.
#[derive(Clone, Debug, Default)]
pub struct LineFormat {
    cells: OnceLock<Arc<Vec<TChar>>>,
    /// Each run with the column after its last cell.
    runs: Option<Arc<[(u32, TChar)]>>,
}

impl LineFormat {
    fn shared(&self) -> &Arc<Vec<TChar>> {
        self.cells
            .get_or_init(|| Arc::new(expand(self.runs.as_deref().unwrap_or_default())))
    }

    pub fn len(&self) -> usize {
        match &self.runs {
            Some(runs) => runs.last().map_or(0, |&(end, _)| end as usize),
            None => self.shared().len(),
        }
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Whether every cell passes, without making the cells.
    pub fn all(&self, mut test: impl FnMut(&TChar) -> bool) -> bool {
        match &self.runs {
            Some(runs) => runs.iter().all(|(_, cell)| test(cell)),
            None => self.shared().iter().all(test),
        }
    }

    /// `scratch` saves growing a new list for every row.
    fn pack(&mut self, scratch: &mut Vec<(u32, TChar)>) {
        if self.runs.is_none() {
            let mut end = 0;
            scratch.clear();
            scratch.extend(self.chunk_by(|a, b| a == b).map(|run| {
                end += run.len() as u32;
                (end, run[0])
            }));
            self.runs = Some(scratch.as_slice().into());
        }
        self.cells = OnceLock::new();
    }

    #[cfg(test)]
    fn is_packed(&self) -> bool {
        self.runs.is_some() && self.cells.get().is_none()
    }
}

impl PartialEq for LineFormat {
    fn eq(&self, other: &Self) -> bool {
        match (&self.runs, &other.runs) {
            // Neighbouring runs always differ, so equal rows have equal runs.
            (Some(a), Some(b)) => Arc::ptr_eq(a, b) || a == b,
            _ => **self == **other,
        }
    }
}

impl Eq for LineFormat {}

/// The formats of the row that is being received: runs while text comes in,
/// cells once something edits them.
#[derive(Default)]
pub(crate) struct OpenFormat {
    /// Each run with the column after its last cell. They count if there are any.
    runs: Vec<(u32, TChar)>,
    cells: OnceLock<Vec<TChar>>,
}

impl OpenFormat {
    pub(crate) fn add(&mut self, cell: TChar, count: usize) {
        if count == 0 {
            return;
        }
        if self.runs.is_empty() {
            if let Some(cells) = self.cells.get_mut().filter(|cells| !cells.is_empty()) {
                cells.resize(cells.len() + count, cell);
                return;
            }
        }
        self.cells.take();
        let end = self.runs.last().map_or(0, |run| run.0) + count as u32;
        match self.runs.last_mut() {
            Some(last) if last.1 == cell => last.0 = end,
            _ => self.runs.push((end, cell)),
        }
    }

    /// Takes the row. One that looks like `last` shares its runs.
    pub(crate) fn take(&mut self, last: &LineFormat) -> LineFormat {
        let cells = self.cells.take();
        if self.runs.is_empty() {
            return cells.unwrap_or_default().into();
        }
        let runs = match &last.runs {
            Some(runs) if **runs == *self.runs => runs.clone(),
            _ => self.runs.as_slice().into(),
        };
        self.runs.clear();
        LineFormat {
            cells: OnceLock::new(),
            runs: Some(runs),
        }
    }
}

impl std::ops::Deref for OpenFormat {
    type Target = Vec<TChar>;
    fn deref(&self) -> &Self::Target {
        self.cells.get_or_init(|| expand(&self.runs))
    }
}

impl std::ops::DerefMut for OpenFormat {
    fn deref_mut(&mut self) -> &mut Self::Target {
        self.cells.get_or_init(|| expand(&self.runs));
        self.runs.clear();
        self.cells.get_mut().expect("the cells were just made")
    }
}

fn expand(runs: &[(u32, TChar)]) -> Vec<TChar> {
    let mut cells = Vec::with_capacity(runs.last().map_or(0, |&(end, _)| end as usize));
    for &(end, cell) in runs {
        cells.resize(end as usize, cell);
    }
    cells
}

impl From<Vec<TChar>> for LineFormat {
    fn from(cells: Vec<TChar>) -> Self {
        Self {
            cells: OnceLock::from(Arc::new(cells)),
            runs: None,
        }
    }
}

impl std::ops::Deref for LineFormat {
    type Target = Vec<TChar>;
    fn deref(&self) -> &Self::Target {
        self.shared()
    }
}

impl std::ops::DerefMut for LineFormat {
    fn deref_mut(&mut self) -> &mut Self::Target {
        self.shared();
        self.runs = None;
        Arc::make_mut(self.cells.get_mut().expect("the cells were just made"))
    }
}

impl<'a> IntoIterator for &'a LineFormat {
    type Item = &'a TChar;
    type IntoIter = std::slice::Iter<'a, TChar>;
    fn into_iter(self) -> Self::IntoIter {
        self.iter()
    }
}

impl<'a> IntoIterator for &'a mut LineFormat {
    type Item = &'a mut TChar;
    type IntoIter = std::slice::IterMut<'a, TChar>;
    fn into_iter(self) -> Self::IntoIter {
        self.iter_mut()
    }
}

pub(crate) fn next_row() -> u64 {
    use std::sync::atomic::{AtomicU64, Ordering};
    static NEXT: AtomicU64 = AtomicU64::new(1);
    NEXT.fetch_add(1, Ordering::Relaxed)
}

/// One screen line. Text is UTF-16 with one `TChar` per code unit, as in
/// Mudlet, so column numbers agree with Mudlet's Lua API and with JavaScript.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Line {
    /// Stable identity of a stored row. The first wrapped segment inherits it.
    pub trigger_row: u64,
    pub text: Vec<u16>,
    pub format: LineFormat,
    /// Arrival time in ms since the epoch, or `NO_TIMESTAMP` / `WRAPPED_TIMESTAMP`.
    pub time: i64,
    /// The line ended with telnet GA/EOR.
    pub prompt: bool,
    /// Columns of white space dropped or added in front when this line was wrapped.
    pub wrap_gap: u16,
}

impl Line {
    pub fn len(&self) -> usize {
        self.text.len()
    }

    pub fn is_empty(&self) -> bool {
        self.text.is_empty()
    }

    pub fn text_string(&self) -> String {
        let mut text = String::new();
        push_utf16(&mut text, &self.text);
        text
    }
}

/// `String::from_utf16_lossy` onto a string, quicker for text that is all ASCII.
pub fn push_utf16(out: &mut String, units: &[u16]) {
    if units
        .chunks(64)
        .all(|part| part.iter().fold(0, |all, unit| all | unit) < 0x80)
    {
        out.reserve(units.len());
        // A block at a time: letter by letter is several times slower.
        let mut block = [0; 64];
        for part in units.chunks(block.len()) {
            for (byte, unit) in block.iter_mut().zip(part) {
                *byte = *unit as u8;
            }
            out.push_str(std::str::from_utf8(&block[..part.len()]).expect("ASCII"));
        }
    } else {
        out.push_str(&String::from_utf16_lossy(units));
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Link {
    pub commands: Vec<String>,
    pub hints: Vec<String>,
    /// For each command a handle of the script function to call in its
    /// place, or 0. The script layer hands these out and resolves them.
    pub functions: Vec<u32>,
}

#[derive(Clone, Debug)]
struct StoredLink {
    link: Arc<Link>,
    cells: usize,
    // A copy in another console or the clipboard keeps the same callback
    // owner alive independently of the source buffer and display snapshots.
    owner: Option<Arc<dyn std::fmt::Debug + Send + Sync>>,
}

/// Clickable links of a buffer, by the id `TChar::link_index` holds.
#[derive(Clone, Debug, Default)]
pub struct LinkStore {
    #[cfg(test)]
    id_limit: Option<u16>,
    links: HashMap<u16, StoredLink>,
    last_id: u16,
    // Only a new local link can accept a callback owner, exactly once.
    pending_callbacks: u16,
}

impl LinkStore {
    pub fn add(&mut self, link: Link) -> u16 {
        let id = self.insert(StoredLink {
            link: Arc::new(link),
            cells: 0,
            owner: None,
        });
        // On exhaustion last_id still names a live link. Never use it
        // to decide which entry gets the new callback owner.
        self.pending_callbacks = id;
        id
    }

    fn insert(&mut self, entry: StoredLink) -> u16 {
        // Never make an earlier row run a newer link's command after wrap.
        // If every ID is in use, the new text remains non-actionable.
        let limit = u16::MAX;
        #[cfg(test)]
        let limit = self.id_limit.unwrap_or(limit);
        if self.links.len() >= usize::from(limit) {
            return 0;
        }
        loop {
            self.last_id = if self.last_id == limit { 1 } else { self.last_id + 1 };
            if let std::collections::hash_map::Entry::Vacant(slot) = self.links.entry(self.last_id) {
                slot.insert(entry);
                return self.last_id;
            }
        }
    }

    fn copy_from(&mut self, source: &Self, id: u16) -> u16 {
        self.pending_callbacks = 0;
        let Some(entry) = source.links.get(&id) else { return 0 };
        self.insert(StoredLink {
            // Snapshots use pointer identity to distinguish successive
            // issues of the same ID. Share only the callback lifetime.
            link: Arc::new((*entry.link).clone()),
            cells: 0,
            owner: entry.owner.clone(),
        })
    }

    /// Attach the host resources for the just-created link. Check the
    /// handle because a link with no visible cells may already be gone.
    pub fn hold_callbacks(&mut self, handle: u32, owner: Arc<dyn std::fmt::Debug + Send + Sync>) {
        let id = std::mem::take(&mut self.pending_callbacks);
        if let Some(entry) = self.links.get_mut(&id) {
            if entry.link.functions.contains(&handle) {
                entry.owner = Some(owner);
            }
        }
    }

    pub(crate) fn retain_cells(&mut self, id: u16, count: usize) {
        if id != 0 {
            if let Some(entry) = self.links.get_mut(&id) {
                entry.cells += count;
            }
        }
    }

    pub(crate) fn release_cells(&mut self, cells: &[TChar]) {
        if !self.links.is_empty() {
            for c in cells {
                self.release_cell(c.link_index);
            }
        }
    }

    fn release_cell(&mut self, id: u16) {
        if id == 0 {
            return;
        }
        if let Some(entry) = self.links.get_mut(&id) {
            entry.cells = entry.cells.saturating_sub(1);
            if entry.cells == 0 {
                self.links.remove(&id);
            }
        }
    }

    pub(crate) fn discard_unused(&mut self, id: u16) {
        if self.links.get(&id).is_some_and(|entry| entry.cells == 0) {
            self.links.remove(&id);
        }
    }

    pub fn get(&self, id: u16) -> Option<&Link> {
        self.shared(id).map(Arc::as_ref)
    }

    /// Hosts can compare identity across snapshots even after an ID wraps.
    pub fn shared(&self, id: u16) -> Option<&Arc<Link>> {
        self.links.get(&id).map(|entry| &entry.link)
    }

    pub fn len(&self) -> usize {
        self.links.len()
    }

    pub fn is_empty(&self) -> bool {
        self.links.is_empty()
    }
}

/// What to do with an empty line from the game.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum BlankLineBehaviour {
    #[default]
    Show,
    Hide,
    ReplaceWithSpace,
}

/// Things the host has to react to; drain with `TBuffer::take_events`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum BufferEvent {
    /// `count` lines were dropped from the top (Mudlet: `sysBufferShrinkEvent`).
    Shrunk { count: usize },
}

pub struct TBuffer {
    pub lines: VecDeque<Line>,
    pub links: LinkStore,
    pub palette: Palette,
    pub blank_line_behaviour: BlankLineBehaviour,
    /// Marks appended text as `Attr::ECHO`.
    pub echoing_text: bool,
    /// Count ambiguous East Asian code points as two columns when wrapping.
    pub wide_ambiguous: bool,
    pub wrap_at: i32,
    pub wrap_indent: i32,
    pub wrap_hanging_indent: i32,
    /// Leave committed rows unwrapped; the caller wraps after its triggers.
    pub defer_wrap: bool,
    /// Marker of the first row committed unwrapped and not yet taken over.
    pub deferred_from: Option<u64>,
    /// Rows of the running trigger passes. A wrap that starts above one stops
    /// before it (Mudlet's mPreTriggerPassLineNumber).
    pub pass_rows: Vec<u64>,
    /// How the last wrap_line() during a trigger pass broke up its rows.
    pub splits: Vec<crate::wrap::Split>,
    /// Rows of the running passes that were removed, as they last were.
    pub detached: Vec<Line>,
    pub cursor_y: i32,
    /// Source of line arrival times; replace it in tests.
    pub clock: fn() -> i64,
    pub(crate) trimmed_total: usize,
    /// Characters added since `trim_units` last counted the buffer.
    pub(crate) uncounted_units: usize,
    append_revision: u64,
    pub(crate) lines_limit: usize,
    pub(crate) batch_delete_size: usize,
    pub(crate) sgr: SgrState,
    pub(crate) parser: ParserState,
    events: Vec<BufferEvent>,
    pub(crate) last_format: LineFormat,
    pack_scratch: Vec<(u32, TChar)>,
    /// The newest row that `pack_old_rows` has seen.
    packed_row: u64,
}

fn system_clock() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

pub fn utf16(s: &str) -> Vec<u16> {
    s.encode_utf16().collect()
}

const SPACE: u16 = b' ' as u16;
const NEWLINE: u16 = b'\n' as u16;

impl Default for TBuffer {
    fn default() -> TBuffer {
        TBuffer::new()
    }
}

impl TBuffer {
    pub fn new() -> TBuffer {
        let palette = Palette::default();
        let sgr = SgrState::new(&palette);
        let mut buffer = TBuffer {
            lines: VecDeque::new(),
            links: LinkStore::default(),
            palette,
            blank_line_behaviour: BlankLineBehaviour::Show,
            echoing_text: false,
            wide_ambiguous: false,
            wrap_at: NO_WRAP,
            wrap_indent: 0,
            wrap_hanging_indent: 0,
            defer_wrap: false,
            deferred_from: None,
            pass_rows: Vec::new(),
            splits: Vec::new(),
            detached: Vec::new(),
            cursor_y: 0,
            clock: system_clock,
            trimmed_total: 0,
            uncounted_units: 0,
            append_revision: 0,
            lines_limit: DEFAULT_LINES_LIMIT,
            batch_delete_size: DEFAULT_BATCH_DELETE_SIZE,
            sgr,
            parser: ParserState::default(),
            events: Vec::new(),
            last_format: LineFormat::default(),
            pack_scratch: Vec::new(),
            packed_row: 0,
        };
        buffer.clear();
        buffer
    }

    pub fn take_events(&mut self) -> Vec<BufferEvent> {
        std::mem::take(&mut self.events)
    }

    pub fn len(&self) -> usize {
        self.lines.len()
    }

    pub fn is_empty(&self) -> bool {
        self.lines.is_empty()
    }

    pub fn line_text(&self, y: usize) -> Option<String> {
        self.lines.get(y).map(Line::text_string)
    }

    /// A Lua read must inspect the entire row, even when a selection ends
    /// before the link that hides it. Keep the raw trigger input unchanged.
    fn withheld_ranges(&self, line: &Line, now: i64, mut mask: impl FnMut(std::ops::Range<usize>)) {
        let mut end = 0;
        for run in line.format.chunk_by(|a, b| a.uri_hint == b.uri_hint) {
            let start = end;
            end += run.len();
            let id = run[0].uri_hint;
            if id == 0 {
                continue;
            }
            let Some(hint) = self.link_hint(id) else {
                // Eviction removes the visibility policy, not the label.
                if self.link_evicted_private(id) {
                    mask(start..end);
                }
                continue;
            };
            let hidden = hint.hidden(now);
            if hidden && hint.whole_line() {
                mask(0..line.len());
                return;
            }
            if hidden || hint.masked() {
                mask(start..end);
            }
        }
    }

    pub(crate) fn visible_units<'a>(&self, line: &'a Line, now: i64) -> Cow<'a, [u16]> {
        let mut units = Cow::Borrowed(line.text.as_slice());
        self.withheld_ranges(line, now, |range| units.to_mut()[range].fill(u16::from(b' ')));
        units
    }

    /// The format new text gets when the caller does not give one.
    pub fn default_format(&self) -> TChar {
        TChar::new(self.palette.fg, self.palette.bg, Attr::empty(), 0)
    }

    fn line_at(&self, y: i32) -> Option<&Line> {
        usize::try_from(y).ok().and_then(|y| self.lines.get(y))
    }

    pub fn lines_limit(&self) -> usize {
        self.lines_limit
    }

    pub fn batch_delete_size(&self) -> usize {
        self.batch_delete_size
    }

    pub fn set_buffer_size(&mut self, limit: usize, batch: usize) {
        let limit = limit.clamp(100, MAX_LINES_LIMIT);
        let batch = if batch >= limit { limit / 10 } else { batch };
        self.lines_limit = limit;
        self.batch_delete_size = batch.max(1);
    }

    pub fn last_line_number(&self) -> usize {
        self.lines.len().saturating_sub(1)
    }

    /// The position of the last character of the last line.
    pub fn end_pos(&self) -> Point {
        let x = self.lines.back().map_or(0, |l| l.len().saturating_sub(1));
        Point::new(x as i32, self.last_line_number() as i32)
    }

    pub fn append_empty_line(&mut self) {
        self.lines.push_back(Line {
            trigger_row: next_row(),
            time: (self.clock)(),
            ..Line::default()
        });
    }

    /// Mudlet runs triggers before it opens the next line, so text a trigger
    /// echoes joins the line it fired on. Take the open empty row below
    /// `row` away for the trigger pass; returns its marker to hand back.
    pub fn close_open_row(&mut self, row: usize) -> Option<u64> {
        let last = self.lines.len().checked_sub(1).filter(|&last| last > row)?;
        if !self.lines[last].is_empty() || self.lines[last - 1].is_empty() {
            return None;
        }
        self.lines.pop_back().map(|line| line.trigger_row)
    }

    /// Whether a trigger already left a fresh line: an empty last row made
    /// after the one `close_open_row` took, or a newline the wrap has yet to
    /// break at. Ask before `finish_wrap`, whose dropped spaces can leave an
    /// empty row too.
    pub fn has_fresh_row(&self, closed: u64) -> bool {
        self.lines
            .back()
            .is_some_and(|line| line.text.last() == Some(&NEWLINE) || (line.is_empty() && line.trigger_row > closed))
    }

    /// Open the next line after a trigger pass, unless an empty one is there.
    pub fn reopen_row(&mut self, closed: u64) {
        if !self.has_fresh_row(closed) {
            self.lines.push_back(Line {
                trigger_row: next_row(),
                time: NO_TIMESTAMP,
                ..Line::default()
            });
            if self.lines.len() > self.lines_limit {
                self.shrink_buffer();
            }
        }
    }

    /// A leading space is dropped from a line that continues a wrapped one;
    /// the line remembers how many were dropped.
    fn drop_space_at_wrap(&mut self, c: u16) -> bool {
        match self.lines.back_mut() {
            Some(last) if c == SPACE && last.is_empty() && last.time == WRAPPED_TIMESTAMP => {
                last.wrap_gap = last.wrap_gap.saturating_add(1);
                true
            }
            _ => false,
        }
    }

    /// Appends `text[sub_start..=sub_start + sub_end]` in one format, then
    /// wraps. A `'\n'` starts a new line.
    #[allow(clippy::too_many_arguments)]
    pub fn append(
        &mut self,
        text: &[u16],
        sub_start: usize,
        sub_end: i64,
        fg: Color,
        bg: Color,
        flags: Attr,
        link_id: u16,
    ) {
        self.append_styled(text, sub_start, sub_end, TChar::new(fg, bg, flags, link_id));
    }

    pub(crate) fn append_styled(&mut self, text: &[u16], sub_start: usize, sub_end: i64, format: TChar) {
        if self.lines.is_empty() {
            self.append_empty_line();
        }
        let last_before = self.lines.len() - 1;
        let length_before = self.lines[last_before].len();
        self.append_line_styled(text, sub_start, sub_end, format);
        if text.is_empty() {
            return;
        }
        self.uncounted_units += text.len();
        self.wrap_after_append(last_before, length_before);
    }

    /// Appends a whole string in the buffer's default colours.
    pub fn append_str(&mut self, text: &str) {
        let text = utf16(text);
        let f = self.default_format();
        self.append(&text, 0, text.len() as i64, f.fg, f.bg, f.flags, 0);
    }

    /// Advances on the two paths that emit TConsoleModelNotifier::linesAppended,
    /// even if wrapping and trimming leave the line count unchanged.
    pub fn append_revision(&self) -> u64 {
        self.append_revision
    }

    fn wrap_after_append(&mut self, last_before: usize, length_before: usize) {
        self.append_revision = self.append_revision.wrapping_add(1);
        // An untouched line cannot need wrapping again: start at the one after it.
        let unchanged = self.lines.get(last_before).is_some_and(|l| l.len() == length_before);
        let start = if unchanged { last_before + 1 } else { last_before };
        // Text that joined a line still in its trigger pass is wrapped with
        // that line when the pass ends: later triggers must see it whole.
        let in_pass = self
            .lines
            .get(start)
            .is_some_and(|l| self.pass_rows.contains(&l.trigger_row));
        if in_pass {
            return;
        }
        self.wrap_line(start as i32, self.wrap_at, self.wrap_indent, self.wrap_hanging_indent);
        if self.lines.len() > self.lines_limit {
            self.shrink_after_append(last_before + 1);
        }
        self.trim_units();
    }

    /// As `append`, without wrapping.
    #[allow(clippy::too_many_arguments)]
    pub fn append_line(
        &mut self,
        text: &[u16],
        sub_start: usize,
        sub_end: i64,
        fg: Color,
        bg: Color,
        flags: Attr,
        link_id: u16,
    ) {
        self.append_line_styled(text, sub_start, sub_end, TChar::new(fg, bg, flags, link_id));
    }

    pub(crate) fn append_line_styled(&mut self, text: &[u16], sub_start: usize, sub_end: i64, mut format: TChar) {
        if sub_end < 0 {
            return;
        }
        if self.lines.is_empty() {
            self.append_empty_line();
        }
        if text.is_empty() {
            return;
        }
        let length = text.len().min(MAX_CHARACTERS_PER_ECHO);
        let end = (sub_start + (sub_end as usize).min(length - 1) + 1).min(text.len());
        if self.echoing_text {
            format.flags |= Attr::ECHO;
        }
        let mut first_char = true;
        for &c in text.get(sub_start..end).unwrap_or(&[]) {
            if c == NEWLINE {
                self.append_empty_line();
                first_char = true;
                continue;
            }
            self.push_char(c, format, &mut first_char);
        }
    }

    fn push_char(&mut self, c: u16, format: TChar, first_char: &mut bool) {
        if *first_char && self.drop_space_at_wrap(c) {
            return;
        }
        let now = (self.clock)();
        let last = self.lines.back_mut().expect("the buffer has a line");
        if *first_char && last.time != WRAPPED_TIMESTAMP {
            last.time = now;
        }
        *first_char = false;
        last.text.push(c);
        last.format.push(format);
        self.links.retain_cells(format.link_index, 1);
    }

    /// Appends text with a format per character (formats from another buffer,
    /// whose links are copied over), ends the line and wraps.
    pub fn append_formatted(&mut self, text: &[u16], formatting: &[TChar], source_links: &LinkStore) {
        if self.lines.is_empty() {
            self.append_empty_line();
        }
        let last_before = self.lines.len() - 1;
        let length_before = self.lines[last_before].len();
        let length = text.len().min(MAX_CHARACTERS_PER_ECHO);
        let default = self.default_format();
        let mut link_map: HashMap<u16, u16> = HashMap::new();
        let mut first_char = true;
        for (i, &c) in text[..length].iter().enumerate() {
            if c == NEWLINE {
                self.append_empty_line();
                first_char = true;
                continue;
            }
            let mut format = formatting.get(i).copied().unwrap_or(default);
            if format.link_index != 0 {
                let old = format.link_index;
                format.link_index = match link_map.get(&old) {
                    Some(&new) => new,
                    None => {
                        let new = self.links.copy_from(source_links, old);
                        link_map.insert(old, new);
                        new
                    }
                };
            }
            if self.echoing_text {
                format.flags |= Attr::ECHO;
            }
            self.push_char(c, format, &mut first_char);
        }
        for id in link_map.into_values() {
            self.links.discard_unused(id);
        }
        self.append_empty_line();
        self.uncounted_units += length;
        self.wrap_after_append(last_before, length_before);
    }

    /// Pads line `y` with `count` spaces in format `pad`.
    pub fn expand_line(&mut self, y: usize, count: usize, pad: TChar) {
        if let Some(line) = self.lines.get_mut(y) {
            line.text.extend(std::iter::repeat_n(SPACE, count));
            line.format.extend(std::iter::repeat_n(pad, count));
            self.links.retain_cells(pad.link_index, count);
        }
    }

    /// Inserts text into a line, padding the line if `at.x` is past its end.
    /// A `y` outside the buffer appends instead.
    pub fn insert_in_line(&mut self, at: Point, text: &[u16], format: TChar) -> bool {
        let text = &text[..text.len().min(MAX_CHARACTERS_PER_ECHO)];
        let Some(size) = self.line_at(at.y).map(Line::len) else {
            self.append_line(
                text,
                0,
                text.len() as i64,
                format.fg,
                format.bg,
                format.flags,
                format.link_index,
            );
            return true;
        };
        if at.x < 0 {
            return false;
        }
        let (x, y) = (at.x as usize, at.y as usize);
        if x >= size {
            self.expand_line(y, x - size, format);
        }
        let line = &mut self.lines[y];
        line.text.splice(x..x, text.iter().copied());
        line.format.splice(x..x, std::iter::repeat_n(format, text.len()));
        self.links.retain_cells(format.link_index, text.len());
        true
    }

    /// Replaces the text between two positions.
    pub fn replace_in_line(&mut self, begin: Point, end: Point, with: &[u16], format: TChar) -> bool {
        let (Some(first), Some(last)) = (self.line_at(begin.y), self.line_at(end.y)) else {
            return false;
        };
        if begin.x < 0 || end.x < 0 || begin.x as usize > first.len() || end.x as usize > last.len() {
            return false;
        }
        if begin.y > end.y || (begin.y == end.y && begin.x > end.x) {
            return false;
        }
        // Keep the replacement style alive if it reuses a removed link.
        self.links.retain_cells(format.link_index, 1);
        for y in begin.y..=end.y {
            let line = &mut self.lines[y as usize];
            let x = if y == begin.y { begin.x as usize } else { 0 };
            // As upstream: lines before the last one keep their final character.
            let x_end = if y == end.y {
                end.x as usize
            } else {
                line.len().saturating_sub(1)
            };
            if x >= x_end {
                continue;
            }
            line.text.drain(x..x_end);
            self.links.release_cells(&line.format[x..x_end]);
            line.format.drain(x..x_end);
        }
        let inserted = self.insert_in_line(begin, with, format);
        self.links.release_cell(format.link_index);
        inserted
    }

    /// Copies `[begin.x, end.x)` of line `begin.y`, with its formats and
    /// links, into `slice` as a line of its own.
    pub fn copy_into(&self, begin: Point, end: Point, slice: &mut TBuffer) {
        slice.clear();
        let Some(line) = self.line_at(begin.y) else { return };
        if begin.x < 0 || begin.x as usize >= line.len() {
            return;
        }
        let from = begin.x as usize;
        let to = (end.x.max(0) as usize).min(line.len());
        if from >= to {
            return;
        }
        let mut formats: Vec<TChar> = line.format[from..to]
            .iter()
            .map(|c| TChar {
                flags: c.flags - Attr::FOUND,
                ..c.copied()
            })
            .collect();
        // Copied cells lose the original URI hint. Scrub both the text
        // and any local action attached on top of a withheld label.
        let mut units = Cow::Borrowed(&line.text[from..to]);
        self.withheld_ranges(line, (self.clock)(), |range| {
            let start = range.start.max(from);
            let end = range.end.min(to);
            if start < end {
                let selected = start - from..end - from;
                units.to_mut()[selected.clone()].fill(u16::from(b' '));
                for cell in &mut formats[selected] {
                    cell.link_index = 0;
                }
            }
        });
        slice.append_formatted(&units, &formats, &self.links);
    }

    pub fn cut_into(&mut self, begin: Point, end: Point, slice: &mut TBuffer) {
        self.copy_into(begin, end, slice);
        let format = self.default_format();
        self.replace_in_line(begin, end, &[], format);
    }

    /// Inserts the first line of `chunk` at `at`.
    pub fn paste(&mut self, at: Point, chunk: &TBuffer) {
        let Some(source) = chunk.lines.front() else { return };
        if at.x < 0 {
            return;
        }
        let y = if self.line_at(at.y).is_some() {
            at.y
        } else {
            self.last_line_number() as i32
        };
        let mut link_map: HashMap<u16, u16> = HashMap::new();
        for (i, (&c, format)) in source.text.iter().zip(&source.format).enumerate() {
            let mut format = format.copied();
            if format.link_index != 0 {
                let links = &mut self.links;
                format.link_index = *link_map
                    .entry(format.link_index)
                    .or_insert_with_key(|old| links.copy_from(&chunk.links, *old));
            }
            self.insert_in_line(Point::new(at.x + i as i32, y), &[c], format);
        }
        for id in link_map.into_values() {
            self.links.discard_unused(id);
        }
    }

    /// Appends the first line of `chunk` as a line.
    pub fn append_buffer(&mut self, chunk: &TBuffer) {
        match chunk.lines.front() {
            Some(line) if !line.is_empty() => self.append_formatted(&line.text, &line.format, &chunk.links),
            _ => self.append(&[NEWLINE], 0, 1, Color::BLACK, Color::BLACK, Attr::empty(), 0),
        }
    }

    /// Whether `where_` can hold the cursor; moves `cursor_y` if so.
    pub fn move_cursor(&mut self, where_: Point) -> bool {
        match self.line_at(where_.y) {
            // As upstream, a column left of the line is a place the cursor can be.
            Some(line) if where_.x <= (line.len() + MAX_CHARACTERS_PER_ECHO) as i32 => {
                self.cursor_y = where_.y;
                true
            }
            _ => false,
        }
    }

    /// Column of `what` in `line` at or after `pos`, or -1.
    ///
    /// Upstream returns -1 whenever the line is at least `pos` long, which
    /// makes it useless; this is the search it was meant to do.
    pub fn find(&self, line: i32, what: &[u16], pos: usize) -> i32 {
        let Some(l) = self.line_at(line) else { return -1 };
        if what.is_empty() || pos > l.len() {
            return -1;
        }
        l.text[pos..]
            .windows(what.len())
            .position(|w| w == what)
            .map_or(-1, |i| (i + pos) as i32)
    }

    /// The parts of a line between occurrences of `splitter`.
    pub fn split(&self, line: i32, splitter: &str) -> Vec<String> {
        match self.line_at(line) {
            Some(l) if !splitter.is_empty() => l.text_string().split(splitter).map(str::to_owned).collect(),
            Some(l) => vec![l.text_string()],
            None => Vec::new(),
        }
    }

    /// The `n` lines before the last one.
    pub fn end_lines(&self, n: usize) -> Vec<String> {
        let last = self.last_line_number();
        (last.saturating_sub(n)..last)
            .filter_map(|i| self.line_text(i))
            .collect()
    }

    /// Colour triggers still match a line its own pass removed
    /// (TBuffer::triggerPassLinesRemoved).
    fn detach(&mut self, from: usize, to: usize) {
        if !self.pass_rows.is_empty() {
            let gone = self.lines.range(from..to);
            self.detached
                .extend(gone.filter(|line| self.pass_rows.contains(&line.trigger_row)).cloned());
        }
    }

    /// Ends the trigger passes begun after the first `n`.
    pub fn end_passes(&mut self, n: usize) {
        self.pass_rows.truncate(n);
        self.detached.retain(|line| self.pass_rows.contains(&line.trigger_row));
    }

    fn clear_lines(&mut self) {
        self.detach(0, self.lines.len());
        self.lines.clear();
        self.links.links.clear();
        self.links.pending_callbacks = 0;
        self.cursor_y = 0;
    }

    /// Empties the buffer; it keeps one empty line without a timestamp.
    pub fn clear(&mut self) {
        self.clear_lines();
        self.lines.push_back(Line {
            trigger_row: next_row(),
            time: NO_TIMESTAMP,
            ..Line::default()
        });
    }

    /// Puts the text and the half-received line of `previous`, whose scripts
    /// are gone, above what this buffer holds. Script links in it become
    /// plain text. Returns how many rows this buffer's own moved down.
    pub(crate) fn resume(&mut self, mut previous: TBuffer) -> usize {
        // The open row of either buffer is the one the next text goes to.
        let empty = |line: Option<&Line>| line.is_none_or(Line::is_empty);
        if self.lines.len() <= 1 && empty(self.lines.front()) {
            self.lines.clear();
        } else if empty(previous.lines.back()) {
            previous.lines.pop_back();
        }
        let mut ids = HashMap::new();
        for line in &mut previous.lines {
            if line.format.iter().all(|cell| cell.link_index == 0) {
                continue;
            }
            for cell in &mut line.format {
                let old = cell.link_index;
                if old != 0 {
                    cell.link_index = *ids.entry(old).or_insert_with(|| {
                        let script = |link: &Link| link.functions.iter().any(|&f| f != 0);
                        if previous.links.get(old).is_none_or(script) {
                            return 0;
                        }
                        self.links.copy_from(&previous.links, old)
                    });
                    self.links.retain_cells(cell.link_index, 1);
                }
            }
        }
        let moved = previous.lines.len();
        previous.lines.append(&mut self.lines);
        self.lines = previous.lines;
        self.cursor_y += moved as i32;
        self.append_revision = self.append_revision.wrapping_add(previous.append_revision);
        // A changed palette has other default colours than the old state holds.
        if self.palette == previous.palette {
            self.sgr = previous.sgr;
        }
        self.parser.resume(previous.parser);
        if self.lines.is_empty() {
            self.clear();
        } else if self.lines.len() > self.lines_limit {
            self.shrink_buffer();
        }
        moved
    }

    pub fn clear_last_line(&mut self) {
        if let Some(last) = self.lines.back_mut() {
            last.text.clear();
            self.links.release_cells(&last.format);
            last.format.clear();
            if last.time == WRAPPED_TIMESTAMP {
                last.time = NO_TIMESTAMP;
            }
        }
    }

    /// The wrap that ends a trigger pass, from row `start` to the end.
    pub fn finish_wrap(&mut self, start: usize) {
        self.wrap_line(start as i32, self.wrap_at, self.wrap_indent, self.wrap_hanging_indent);
        if let Some(last) = self.lines.back_mut() {
            if last.is_empty() && last.time == WRAPPED_TIMESTAMP {
                last.time = NO_TIMESTAMP;
            }
        }
        if self.lines.len() > self.lines_limit {
            self.shrink_buffer();
        }
    }

    pub fn shrink_buffer(&mut self) {
        self.shrink_after_append(0);
    }

    pub(crate) fn shrink_after_append(&mut self, previous_len: usize) {
        let excess = self.lines.len().saturating_sub(self.lines_limit);
        let count = if previous_len > self.lines_limit {
            // After a limit reduction, catch up to the size a normal one-line
            // overflow would leave, so the next trim is a full batch away.
            self.batch_delete_size + excess.saturating_sub(1)
        } else {
            // A multi-line append still drops only one batch unless the
            // buffer needs a larger trim to respect its hard limit.
            self.batch_delete_size.max(excess)
        }
        .min(self.lines.len());
        self.drop_oldest(count);
    }

    fn drop_oldest(&mut self, count: usize) {
        self.trimmed_total = self.trimmed_total.saturating_add(count);
        self.detach(0, count);
        for line in self.lines.drain(..count) {
            if !self.links.is_empty() {
                self.links.release_cells(&line.format);
            }
        }
        self.cursor_y = (self.cursor_y - count as i32).max(0);
        if count > 0 {
            self.events.push(BufferEvent::Shrunk { count });
        }
    }

    /// Makes rows small that have moved far up. The newest rows, which are on
    /// screen and which scripts work on, keep their cells.
    pub(crate) fn pack_old_rows(&mut self) {
        let old = self.lines.len().saturating_sub(UNPACKED_ROWS);
        let mut scratch = std::mem::take(&mut self.pack_scratch);
        let seen = self.packed_row;
        for line in self.lines.range_mut(old.saturating_sub(UNPACKED_ROWS)..old).rev() {
            if line.trigger_row == seen {
                break;
            }
            line.format.pack(&mut scratch);
            line.text.shrink_to_fit();
        }
        self.pack_scratch = scratch;
        if let Some(y) = old.checked_sub(1) {
            self.packed_row = self.lines[y].trigger_row;
        }
    }

    /// Drops the oldest rows while the buffer holds too many characters. The
    /// newest text and the open row stay.
    pub(crate) fn trim_units(&mut self) {
        let limit = MIN_UNITS_LIMIT.max(self.lines_limit.saturating_mul(UNITS_PER_LINE));
        if self.uncounted_units < limit / 16 {
            return;
        }
        self.uncounted_units = 0;
        let mut total: usize = self.lines.iter().map(Line::len).sum();
        let mut count = 0;
        while total > limit && count + 2 < self.lines.len() {
            total -= self.lines[count].len();
            count += 1;
        }
        self.drop_oldest(count);
    }

    pub fn delete_line(&mut self, y: i32) -> bool {
        self.delete_lines(y, y)
    }

    /// Deletes lines `from..=to`.
    pub fn delete_lines(&mut self, from: i32, to: i32) -> bool {
        if from < 0 || to < from || self.line_at(to).is_none() {
            return false;
        }
        let (from, to) = (from as usize, to as usize);
        // A wrapped continuation left behind becomes the start of its line and
        // takes over the timestamp of the part that goes.
        if self.lines.get(to + 1).is_some_and(|l| l.time == WRAPPED_TIMESTAMP) {
            if let Some(time) = (from..=to)
                .rev()
                .map(|i| self.lines[i].time)
                .find(|t| *t != WRAPPED_TIMESTAMP)
            {
                self.lines[to + 1].time = time;
            }
        }
        self.detach(from, to + 1);
        for line in self.lines.drain(from..=to) {
            self.links.release_cells(&line.format);
        }
        true
    }

    /// Keeps the cells of one row that `keep` accepts, by column, unit and format.
    pub fn retain_cells(&mut self, y: usize, mut keep: impl FnMut(usize, u16, &TChar) -> bool) {
        let line = &mut self.lines[y];
        let units = std::mem::take(&mut line.text);
        let cells: Vec<TChar> = line.format.drain(..).collect();
        let mut gone = Vec::new();
        for (x, (unit, cell)) in units.into_iter().zip(cells).enumerate() {
            if keep(x, unit, &cell) {
                line.text.push(unit);
                line.format.push(cell);
            } else {
                gone.push(cell);
            }
        }
        self.links.release_cells(&gone);
    }

    fn range_is_valid(&self, begin: Point, end: Point) -> bool {
        begin.x >= 0
            && begin.y >= 0
            && (end.x > begin.x || end.y > begin.y)
            && self.line_at(end.y).is_some()
            && self.line_at(begin.y).is_some_and(|l| (begin.x as usize) < l.len())
    }

    /// Runs `apply` over the formats between two positions.
    fn apply_to_range(&mut self, begin: Point, end: Point, mut apply: impl FnMut(&mut TChar)) -> bool {
        if !self.range_is_valid(begin, end) {
            return false;
        }
        for y in begin.y..=end.y {
            let line = &mut self.lines[y as usize];
            let from = if y == begin.y { begin.x as usize } else { 0 };
            let to = if y == end.y {
                (end.x.max(0) as usize).min(line.len())
            } else {
                line.len()
            };
            for c in line.format.get_mut(from..to.max(from)).unwrap_or(&mut []) {
                let old = c.link_index;
                apply(c);
                if old != c.link_index {
                    self.links.retain_cells(c.link_index, 1);
                    self.links.release_cell(old);
                }
            }
        }
        true
    }

    /// Sets or clears attributes; `Attr::TEST_MASK` limits what can change.
    pub fn apply_attribute(&mut self, begin: Point, end: Point, attributes: Attr, state: bool) -> bool {
        let attributes = attributes & Attr::TEST_MASK;
        self.apply_to_range(begin, end, |c| c.flags.set(attributes, state))
    }

    pub fn apply_fg_color(&mut self, begin: Point, end: Point, color: Color) -> bool {
        self.apply_to_range(begin, end, |c| {
            c.fg = color;
            c.explicit_fg = true;
        })
    }

    pub fn apply_bg_color(&mut self, begin: Point, end: Point, color: Color) -> bool {
        self.apply_to_range(begin, end, |c| {
            c.bg = color;
            c.explicit_bg = true;
        })
    }

    /// Makes the text between two positions a link.
    pub fn apply_link(&mut self, begin: Point, end: Point, link: Link) -> bool {
        // A refused range must not leave an unused link in the store.
        if !self.range_is_valid(begin, end) {
            return false;
        }
        let id = self.links.add(link);
        if id == 0 {
            return false;
        }
        let applied = self.apply_to_range(begin, end, |c| c.link_index = id);
        self.links.discard_unused(id);
        applied
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn buf() -> TBuffer {
        let mut b = TBuffer::new();
        b.clock = || 1000;
        b
    }

    fn texts(b: &TBuffer) -> Vec<String> {
        b.lines.iter().map(Line::text_string).collect()
    }

    #[test]
    fn append_splits_on_newline() {
        let mut b = buf();
        b.append_str("one\ntwo");
        assert_eq!(texts(&b), ["one", "two"]);
        assert_eq!(b.lines[0].time, 1000);
        assert_eq!(b.lines[0].format.len(), 3);
        assert_eq!(b.end_pos(), Point::new(2, 1));
    }

    #[test]
    fn append_takes_sub_range_and_marks_echo() {
        let mut b = buf();
        b.echoing_text = true;
        let t = utf16("abcdef");
        b.append(&t, 1, 2, Color::BLACK, Color::BLACK, Attr::BOLD, 0);
        assert_eq!(texts(&b), ["bcd"]);
        assert_eq!(b.lines[0].format[0].flags, Attr::BOLD | Attr::ECHO);
        b.append(&t, 0, -1, Color::BLACK, Color::BLACK, Attr::empty(), 0);
        assert_eq!(texts(&b), ["bcd"]);
    }

    #[test]
    fn insert_pads_and_replace_edits() {
        let mut b = buf();
        b.append_str("abc");
        let f = b.default_format();
        assert!(b.insert_in_line(Point::new(5, 0), &utf16("X"), f));
        assert_eq!(texts(&b), ["abc  X"]);
        assert!(b.replace_in_line(Point::new(0, 0), Point::new(3, 0), &utf16("hello"), f));
        assert_eq!(texts(&b), ["hello  X"]);
        assert_eq!(b.lines[0].format.len(), 8);
        assert!(!b.replace_in_line(Point::new(4, 0), Point::new(2, 0), &[], f));
        assert!(!b.replace_in_line(Point::new(0, 0), Point::new(99, 0), &[], f));
        assert!(!b.insert_in_line(Point::new(-1, 0), &utf16("X"), f));
    }

    #[test]
    fn copy_cut_paste_carry_formats_and_links() {
        let mut b = buf();
        b.append_str("hello world");
        let link = Link {
            commands: vec!["look".into()],
            hints: vec!["Look".into()],
            ..Link::default()
        };
        assert!(b.apply_link(Point::new(6, 0), Point::new(11, 0), link.clone()));
        assert!(b.apply_attribute(Point::new(6, 0), Point::new(11, 0), Attr::FOUND | Attr::BOLD, true));
        assert_eq!(b.links.len(), 1);

        let mut slice = buf();
        b.copy_into(Point::new(6, 0), Point::new(11, 0), &mut slice);
        assert_eq!(slice.line_text(0).unwrap(), "world");
        let c = slice.lines[0].format[0];
        assert_eq!(c.flags, Attr::BOLD);
        assert_eq!(slice.links.get(c.link_index), Some(&link));

        let mut target = buf();
        target.append_str("say ");
        target.paste(Point::new(4, 0), &slice);
        assert_eq!(target.line_text(0).unwrap(), "say world");
        assert_eq!(target.links.get(target.lines[0].format[4].link_index), Some(&link));

        b.cut_into(Point::new(0, 0), Point::new(6, 0), &mut slice);
        assert_eq!(slice.line_text(0).unwrap(), "hello ");
        assert_eq!(texts(&b), ["world"]);

        let mut other = buf();
        other.append_buffer(&slice);
        assert_eq!(texts(&other), ["hello ", ""]);
    }

    fn callback_link(label: &str) -> Link {
        Link {
            hints: vec![label.to_owned()],
            commands: vec![String::new()],
            functions: vec![7],
        }
    }

    fn full_console() -> crate::Console {
        let mut c = crate::Console::new();
        c.buffer.links.id_limit = Some(1);
        c.echo_link("ab", callback_link("first"), false);
        c
    }

    fn assert_refused_owner(store: &mut LinkStore) {
        // Even a matching handle cannot attach to the previous link.
        let owner = Arc::new(());
        let weak = Arc::downgrade(&owner);
        store.hold_callbacks(7, owner);
        assert!(weak.upgrade().is_none());
        assert_eq!(store.len(), 1);
        assert_eq!(store.get(1), Some(&callback_link("first")));
        assert!(store.get(0).is_none());
    }

    #[test]
    fn link_exhaustion_echo_and_set_preserve_the_live_owner() {
        let mut c = full_console();
        let first = c.buffer.links.shared(1).unwrap().clone();
        let owner = Arc::new(());
        let live = Arc::downgrade(&owner);
        c.buffer.links.hold_callbacks(7, owner);
        c.echo_link("x", callback_link("second"), false);
        assert_eq!(c.buffer.lines[0].text_string(), "abx");
        assert_eq!(c.buffer.lines[0].format[2].link_index, 0);
        assert_refused_owner(&mut c.buffer.links);
        assert!(live.upgrade().is_some());
        assert!(c.move_cursor_end());
        assert!(c.insert_link("y", callback_link("at end"), false));
        assert_eq!(c.buffer.lines[0].format[3].link_index, 0);
        assert_refused_owner(&mut c.buffer.links);
        assert!(c.move_cursor(0, 0));
        c.select_section(0, 1);
        assert!(!c.set_link(callback_link("replacement")));
        assert_eq!(c.buffer.lines[0].format[0].link_index, 1);
        assert!(Arc::ptr_eq(&first, c.buffer.links.shared(1).unwrap()));
        c.buffer.clear();
        assert!(live.upgrade().is_none());
        c.echo_link("c", callback_link("third"), false);
        assert!(!Arc::ptr_eq(&first, c.buffer.links.shared(1).unwrap()));
    }

    #[test]
    fn link_exhaustion_keeps_trigger_and_cursor_insertions_inert() {
        for trigger in [true, false] {
            let mut c = full_console();
            assert!(c.move_cursor(0, 0));
            // A host can choose an existing linked cell as its current style.
            c.format = c.buffer.lines[0].format[0];
            assert!(c.insert_link_during("X", callback_link("insert"), true, trigger));
            let row = &c.buffer.lines[0];
            assert_eq!(row.text_string(), "Xab");
            assert_eq!(
                row.format.iter().map(|cell| cell.link_index).collect::<Vec<_>>(),
                [0, 1, 1]
            );
            assert_eq!(c.cursor(), Point::new(if trigger { 0 } else { 1 }, 0));
            assert_refused_owner(&mut c.buffer.links);
        }
    }

    #[test]
    fn link_exhaustion_paste_and_append_never_reuse_a_live_id() {
        let mut source = crate::Console::new();
        source.echo_link("xy", callback_link("source"), false);
        let owner = Arc::new(());
        let weak = Arc::downgrade(&owner);
        source.buffer.links.hold_callbacks(7, owner);
        let mut dest = full_console();
        dest.buffer.paste(Point::new(2, 0), &source.buffer);
        dest.buffer.append_buffer(&source.buffer);
        source.buffer.clear();
        assert!(weak.upgrade().is_none());
        let row = &dest.buffer.lines[0];
        assert_eq!(row.text_string(), "abxyxy");
        assert!(row.format[..2].iter().all(|c| c.link_index == 1));
        assert!(row.format[2..].iter().all(|c| c.link_index == 0));
        assert_refused_owner(&mut dest.buffer.links);
    }

    #[test]
    fn pasted_links_get_fresh_identity_but_share_callback_lifetime() {
        let mut clipboard = buf();
        clipboard.append_str("X");
        let link = Link {
            commands: vec![String::new()],
            hints: vec!["Run".into()],
            functions: vec![7],
        };
        let start = Point::new(0, 0);
        assert!(clipboard.apply_link(start, Point::new(1, 0), link.clone()));
        let owner = Arc::new(());
        let weak = Arc::downgrade(&owner);
        clipboard.links.hold_callbacks(7, owner);

        let mut target = buf();
        target.paste(start, &clipboard);
        let first = target.links.shared(1).unwrap().clone();
        target.clear();
        target.links.last_id = u16::MAX;
        target.paste(start, &clipboard);
        clipboard.clear();
        let second = target.links.shared(1).unwrap();
        assert_eq!(second.as_ref(), &link);
        assert!(!Arc::ptr_eq(&first, second));
        assert!(weak.upgrade().is_some());
        target.clear();
        // A published snapshot may still hold the old link, but no callback.
        assert_eq!(first.as_ref(), &link);
        assert!(weak.upgrade().is_none());
    }

    #[test]
    fn wrapped_links_last_until_the_final_cell_is_replaced() {
        let mut b = buf();
        b.append_str("abcdefgh");
        assert!(b.apply_link(Point::new(0, 0), Point::new(8, 0), Link::default()));
        let id = b.lines[0].format[0].link_index;
        b.wrap_at = 4;
        b.wrap_line(0, 4, 0, 0);
        assert_eq!(b.lines.len(), 2);
        assert!(b.delete_line(0));
        assert!(b.links.get(id).is_some());
        let style = b.lines[0].format[0];
        assert!(b.replace_in_line(Point::new(0, 0), Point::new(4, 0), &utf16("x"), style));
        assert!(b.links.get(id).is_some());
        b.links.last_id = u16::MAX;
        assert!(b.apply_link(Point::new(0, 0), Point::new(1, 0), Link::default()));
        assert_ne!(b.lines[0].format[0].link_index, id);
        assert!(b.links.get(id).is_none());
        b.clear_last_line();
        assert!(b.links.is_empty());
    }

    #[test]
    fn apply_attribute_over_lines() {
        let mut b = buf();
        b.append_str("abc\ndef");
        assert!(b.apply_attribute(Point::new(1, 0), Point::new(2, 1), Attr::ITALIC, true));
        let flags = |y: usize, x: usize| b.lines[y].format[x].flags;
        assert_eq!(flags(0, 0), Attr::empty());
        assert_eq!(flags(0, 2), Attr::ITALIC);
        assert_eq!(flags(1, 1), Attr::ITALIC);
        assert_eq!(flags(1, 2), Attr::empty());
        assert!(!b.apply_attribute(Point::new(1, 0), Point::new(1, 0), Attr::ITALIC, true));
        assert!(!b.apply_attribute(Point::new(3, 0), Point::new(4, 0), Attr::ITALIC, true));
        assert!(b.apply_fg_color(Point::new(0, 0), Point::new(1, 0), Color::rgb(1, 2, 3)));
        assert_eq!(b.lines[0].format[0].fg, Color::rgb(1, 2, 3));
        // An attribute outside the mask cannot be set this way.
        assert!(b.apply_attribute(Point::new(0, 0), Point::new(1, 0), Attr::SELECTED, true));
        assert_eq!(b.lines[0].format[0].flags, Attr::empty());
    }

    #[test]
    fn find_split_end_lines() {
        let mut b = buf();
        b.append_str("a, b, c\nlast\n");
        let comma = utf16(", ");
        assert_eq!(b.find(0, &comma, 0), 1);
        assert_eq!(b.find(0, &comma, 2), 4);
        assert_eq!(b.find(0, &utf16("zz"), 0), -1);
        assert_eq!(b.find(9, &comma, 0), -1);
        assert_eq!(b.split(0, ", "), ["a", "b", "c"]);
        assert_eq!(b.end_lines(2), ["a, b, c", "last"]);
    }

    #[test]
    fn shrink_and_buffer_size() {
        let mut b = buf();
        b.set_buffer_size(1, 5000);
        assert_eq!((b.lines_limit(), b.batch_delete_size()), (100, 10));
        for i in 0..101 {
            b.append_str(&format!("line {i}\n"));
        }
        // 102 lines went over the limit once: the 10 oldest are gone.
        assert_eq!(b.take_events(), [BufferEvent::Shrunk { count: 10 }]);
        assert_eq!(b.line_text(0).unwrap(), "line 10");
        assert!(b.len() <= 100);
    }

    #[test]
    fn bulk_append_over_limit_by_two_removes_one_batch() {
        let mut b = buf();
        b.set_buffer_size(100, 10);
        b.append_str(&"row\n".repeat(101));
        assert_eq!(b.take_events(), [BufferEvent::Shrunk { count: 10 }]);
        assert_eq!(b.len(), 92);
    }

    #[test]
    fn reduced_limit_preserves_a_full_batch_between_trims() {
        let mut b = buf();
        b.append_str(&"old\n".repeat(200));
        b.set_buffer_size(100, 10);
        b.append_str("new\n");
        assert_eq!(b.len(), 91);
        b.take_events();
        for _ in 0..9 {
            b.append_str("row\n");
        }
        assert!(b.take_events().is_empty());
        b.append_str("last\n");
        assert_eq!(b.take_events(), [BufferEvent::Shrunk { count: 10 }]);
    }

    #[test]
    fn reduced_limit_catches_up_on_next_output() {
        let mut b = buf();
        b.append_str(&"old\n".repeat(500));
        b.set_buffer_size(100, 1);
        b.append_str("new\n");
        assert_eq!(b.len(), 100);
        assert_eq!(b.end_lines(1), ["new"]);
    }

    #[test]
    fn delete_lines_and_clear() {
        let mut b = buf();
        b.append_str("a\nb\nc");
        assert!(b.delete_lines(0, 1));
        assert_eq!(texts(&b), ["c"]);
        assert!(!b.delete_lines(1, 0));
        assert!(!b.delete_line(5));
        b.clear();
        assert_eq!(b.len(), 1);
        assert_eq!(b.lines[0].time, NO_TIMESTAMP);
        assert!(b.move_cursor(Point::new(0, 0)));
        assert!(!b.move_cursor(Point::new(0, 1)));
    }
}

#[cfg(test)]
mod identity_tests {
    use super::*;

    #[test]
    fn rows_far_up_take_less_memory_and_read_the_same() {
        let text: String = (0..1000)
            .map(|i| format!("\x1b[3{}mrow {i} \x1b[1mbold\x1b[0m end\n", i % 8))
            .collect();
        let (mut b, mut whole) = (TBuffer::new(), TBuffer::new());
        b.feed(text.as_bytes(), true);
        whole.feed(text.as_bytes(), true);
        let packed = |b: &TBuffer| b.lines.iter().filter(|line| line.format.is_packed()).count();
        assert_eq!(packed(&b), 1000, "nothing has read their cells");
        let runs = |line: &Line| line.format.runs.as_ref().map_or(3, |runs| runs.len());
        assert!(b.lines.iter().take(1000).all(|line| runs(line) == 3));
        let cells = |i: usize| (b.lines[i].text.len(), b.lines[i].format.as_slice().len());
        assert!((0..1000).all(|i| cells(i).0 == cells(i).1));
        assert_eq!(packed(&b), 0, "read rows have their cells back");
        // Read rows give their cells up once they are far up, also between rows that nothing read.
        let first = b.lines.len() - UNPACKED_ROWS;
        b.feed(text.as_bytes(), true);
        assert!(b
            .lines
            .iter()
            .skip(first)
            .take(1000)
            .all(|line| line.format.is_packed()));
        let last = b.lines.len() - UNPACKED_ROWS;
        for y in [last, last + 2] {
            assert_eq!(b.lines[y].format.first(), b.lines[y].format.get(1));
            assert!(!b.lines[y].format.is_packed());
        }
        // A wrapped line moves several rows up at once, and nothing read the last of them.
        b.wrap_at = 5;
        let before = b.lines.len();
        b.feed(b"one two three four five\n", true);
        assert_eq!(b.lines.len() - before, 5);
        assert!([last, last + 2].iter().all(|&y| b.lines[y].format.is_packed()));
        assert_eq!(b.lines[0].format[0].fg, b.palette.ansi[0]);
        assert_eq!(b.lines[0].format[5], b.lines[0].format[0]);
        assert_eq!(b.lines[0].format[6].fg, b.palette.ansi[8], "bold is bright");
        assert_eq!(b.lines[0].format[10].fg, b.palette.fg);
        // An edit counts, also after the row is packed again.
        whole.lines[3].format[0].flags = Attr::ITALIC;
        whole.lines[3].format.pack(&mut Vec::new());
        assert_eq!(whole.lines[3].format[0].flags, Attr::ITALIC);
        assert_ne!(whole.lines[3].format, b.lines[3].format);
    }

    #[test]
    fn an_open_row_reads_the_same_as_runs_and_as_cells() {
        let cell = |n: u8| TChar::new(Color::rgb(n, n, n), Color::rgb(0, 0, 0), Attr::empty(), 0);
        // Each step adds a run, reads the cells (0) or edits them (9).
        for steps in [
            &[(1, 2), (1, 1), (2, 3)][..],
            &[(1, 2), (0, 0), (1, 1), (0, 0), (2, 0)],
            &[(1, 2), (9, 0), (1, 1), (2, 2), (0, 0)],
            &[(9, 0), (1, 1), (0, 0), (9, 0), (3, 2)],
            &[],
        ] {
            let (mut open, mut plain) = (OpenFormat::default(), Vec::new());
            for &(n, count) in steps {
                match n {
                    0 => assert_eq!(*open, plain),
                    9 => {
                        open.push(cell(9));
                        plain.push(cell(9));
                    }
                    _ => {
                        open.add(cell(n), count);
                        plain.resize(plain.len() + count, cell(n));
                    }
                }
            }
            let row = open.take(&LineFormat::default());
            let whole = LineFormat::from(plain.clone());
            assert!(row == whole && whole == row, "{steps:?}");
            assert_eq!((row.len(), row.is_empty()), (plain.len(), plain.is_empty()));
            let mut packed = whole.clone();
            packed.pack(&mut Vec::new());
            assert!(packed == row && row == packed, "{steps:?}");
            assert!(row.all(|c| *c != cell(7)));
            assert_eq!(row.all(|c| *c != cell(2)), !plain.contains(&cell(2)));
            assert_eq!(*row, plain);
            // Nothing of this row is left for the next one.
            assert!(open.is_empty() && open.take(&row).is_empty());
            open.add(cell(5), 2);
            assert_eq!(*open.take(&row), [cell(5); 2]);
        }
    }

    #[test]
    fn committed_rows_keep_distinct_ids_and_share_styles_until_edited() {
        let mut b = TBuffer::new();
        b.feed(b"abcdefgh\nijklmnop\n", true);
        let id = b.lines[1].trigger_row;
        assert_ne!(id, 0);
        assert_ne!(id, b.lines[0].trigger_row);
        let snapshot = b.lines[0].format.clone();
        let shared = |a: &LineFormat, b: &LineFormat| Arc::ptr_eq(a.runs.as_ref().unwrap(), b.runs.as_ref().unwrap());
        assert!(shared(&snapshot, &b.lines[1].format));
        b.lines[0].format[0].link_index = 7;
        assert_eq!(snapshot[0].link_index, 0);
        assert_eq!(b.lines[1].format[0].link_index, 0);
        b.delete_line(0);
        b.wrap_line(0, 4, 0, 0);
        assert_eq!(b.lines[0].trigger_row, id);
        assert_ne!(b.lines[1].trigger_row, id);
    }
}
