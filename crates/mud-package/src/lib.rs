// Follows Mudlet src/XMLimport.cpp at e78d575.
// Copyright (C) 2008-2013 by Heiko Koehn, 2014 by Ahmed Charles, 2016-2023 by
// Stephen Lyons, 2016-2017 by Ian Adkins. GPL-2.0-or-later upstream; this port
// GPL-3.0-or-later.

//! Read and write Mudlet packages without evaluating Lua or extracting to disk.
pub mod profile;
use std::{
    collections::BTreeMap,
    fs::File,
    io::{self, Cursor, Read, Seek},
    path::Path,
    str,
    sync::{Arc, Mutex},
};

use roxmltree::{Document, Node, ParsingOptions};
use zip::ZipArchive;

/// Local installs, including startup lists and module reloads.
pub const MAX_ARCHIVE: u64 = 48 * 1024 * 1024;
/// Only applies to explicitly selected, file-backed local packages.
/// The browser version keeps files in its 32-bit memory, so it stops earlier.
pub const MAX_LOCAL_ARCHIVE: u64 = if cfg!(target_pointer_width = "32") { 768 } else { 2048 } * 1024 * 1024;
/// Unpacked size of one package, and of the PNG images of all packages in a profile.
pub const MAX_LOCAL_TOTAL: u64 = if cfg!(target_pointer_width = "32") { 1024 } else { 4096 } * 1024 * 1024;
const MAX_LOCAL_ENTRIES: usize = 12_000;
const MAX_DATABASE: u64 = 24 * 1024 * 1024;
const MAX_FILE: u64 = 16 * 1024 * 1024;
const MAX_TOTAL: u64 = 64 * 1024 * 1024;
const MAX_ENTRIES: usize = 4096;
// Trigger and alias dispatch descend through these folders recursively.
const MAX_GROUPS: usize = 64;

/// A parsed package. Folders are flattened to group names, and disabled items are left out.
#[derive(Debug, Default)]
pub struct Package {
    pub name: String,
    /// Literal assignments from config.lua. Dynamic expressions are ignored.
    pub info: BTreeMap<String, String>,
    pub scripts: Vec<Script>,
    pub aliases: Vec<Alias>,
    pub keys: Vec<Key>,
    pub buttons: Vec<Button>,
    pub triggers: Vec<Trigger>,
    pub timers: Vec<Timer>,
    /// Active definitions skipped because they need unsupported semantics.
    pub skipped: Vec<String>,
    /// Relative archive paths, including XML, config.lua and nested archives.
    pub files: BTreeMap<String, Vec<u8>>,
    /// Local artwork excluded from `files` and loaded on demand.
    pub lazy: Option<LazyImages>,
}

type ImageIndex = BTreeMap<String, (usize, u64)>;

/// Clones share one open archive so file replacement cannot redirect reads.
#[derive(Clone, Debug)]
pub struct LazyImages {
    archive: Arc<Mutex<ZipArchive<File>>>,
    images: Arc<ImageIndex>,
}

impl LazyImages {
    pub fn names(&self) -> impl Iterator<Item = &str> {
        self.images.keys().map(String::as_str)
    }

    pub fn size(&self) -> usize {
        self.images.values().map(|(_, size)| *size as usize).sum()
    }

    pub fn file_size(&self, name: &str) -> Option<u64> {
        self.images.get(name).map(|(_, size)| *size)
    }

    /// Unpacks one image. Fails when its real size differs from the one in the index.
    pub fn read(&self, name: &str) -> io::Result<Vec<u8>> {
        let &(index, size) = self.images.get(name).ok_or(io::ErrorKind::NotFound)?;
        let mut archive = self.archive.lock().map_err(|_| invalid("image archive unavailable"))?;
        let entry = archive.by_index(index).map_err(invalid)?;
        let mut data = Vec::with_capacity(size as usize);
        entry.take(size + 1).read_to_end(&mut data)?;
        if data.len() as u64 != size {
            return Err(invalid("incorrect image size"));
        }
        Ok(data)
    }
}

#[derive(Debug, PartialEq, Eq)]
pub struct Button {
    pub group: bool,
    pub name: String,
    pub parent: Option<usize>,
    pub code: String,
    pub up: String,
    pub down: String,
    pub css: String,
    pub location: i32,
    pub vertical: bool,
    /// Columns of a vertical bar, rows of a horizontal one.
    pub columns: u32,
    pub offset: u32,
    pub rotation: u8,
    pub toggle: bool,
    pub checked: bool,
}

/// A script with the events it handles.
#[derive(Debug, PartialEq, Eq)]
pub struct Script {
    pub name: String,
    pub code: String,
    pub events: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Key {
    pub groups: Vec<String>,
    pub name: String,
    pub code: String,
    pub command: String,
    pub key_code: i32,
    pub modifiers: i32,
}

#[derive(Debug, PartialEq, Eq)]
pub struct Alias {
    pub groups: Vec<String>,
    pub name: String,
    pub regex: String,
    pub code: String,
    pub command: String,
}

/// One line of a Mudlet trigger, by its pattern type.
#[derive(Debug, PartialEq, Eq)]
pub enum Pattern {
    Substring(String),
    Regex(String),
    Begin(String),
    Exact(String),
    Prompt,
    Spacer(u32),
    LuaCondition(String),
    Color(i32, i32),
}

#[derive(Debug, PartialEq, Eq)]
pub struct Trigger {
    /// A patterned TriggerGroup remains a group when inspected.
    pub group: bool,
    /// Index of the enclosing non-folder action in this package.
    pub parent: Option<usize>,
    pub filter: bool,
    pub sound: Option<String>,
    pub stay_open: u32,
    /// Foreground and background RGB. None leaves that channel unchanged.
    pub colorizer: Option<[Option<[u8; 3]>; 2]>,
    pub name: String,
    pub groups: Vec<String>,
    pub code: String,
    pub command: String,
    pub patterns: Vec<Pattern>,
    pub match_all: bool,
    pub line_delta: Option<u32>,
}

#[derive(Debug, PartialEq, Eq)]
pub struct Timer {
    /// Index of the enclosing non-folder action in this package.
    pub parent: Option<usize>,
    pub name: String,
    pub groups: Vec<String>,
    pub code: String,
    pub command: String,
    pub interval_ms: u64,
}

fn invalid(error: impl ToString) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, error.to_string())
}

// Windows device names (with any extension) open the device, and trailing
// dots and spaces are dropped, so such a name can alias another file.
fn windows_alias(name: &str) -> bool {
    let stem = name.split('.').next().unwrap_or(name).trim_end_matches(' ');
    let device = match stem.len() {
        6 => stem.eq_ignore_ascii_case("conin$"),
        7 => stem.eq_ignore_ascii_case("conout$"),
        3 => ["con", "prn", "aux", "nul"]
            .iter()
            .any(|d| stem.eq_ignore_ascii_case(d)),
        // Windows also reads the superscripts ¹, ² and ³ as port numbers.
        4 | 5 => stem.split_at_checked(3).is_some_and(|(kind, digit)| {
            (kind.eq_ignore_ascii_case("com") || kind.eq_ignore_ascii_case("lpt"))
                && matches!(
                    digit,
                    "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" | "\u{b9}" | "\u{b2}" | "\u{b3}"
                )
        }),
        _ => false,
    };
    device || name.ends_with(['.', ' '])
}

fn valid_component(name: &str) -> bool {
    !matches!(name, "" | "." | "..")
        && !name.contains(['/', '\\', ':'])
        && !name.chars().any(char::is_control)
        && !windows_alias(name)
}

fn read_member(
    files: &mut BTreeMap<String, Vec<u8>>,
    remaining: &mut u64,
    name: String,
    size: u64,
    reader: impl Read,
) -> io::Result<()> {
    // Map packages can ship a large database alongside small Lua and XML files.
    let database = Path::new(&name)
        .extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| {
            ["db", "sqlite", "sqlite3"]
                .iter()
                .any(|suffix| ext.eq_ignore_ascii_case(suffix))
        });
    let limit = (*remaining).min(if database { MAX_DATABASE } else { MAX_FILE });
    if size > limit {
        return Err(invalid(format!("archive size limit exceeded at {name:?}")));
    }
    let mut bytes = Vec::new();
    reader.take(limit + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 != size {
        return Err(invalid(format!("incorrect size for {name:?}")));
    }
    *remaining -= size;
    if files.insert(name, bytes).is_some() {
        return Err(invalid("duplicate archive path"));
    }
    Ok(())
}

impl Package {
    /// Reads a package file of up to 48 MiB into memory. See `from_bytes`.
    pub fn open(path: impl AsRef<Path>) -> io::Result<Self> {
        let mut data = Vec::new();
        File::open(path)?.take(MAX_ARCHIVE + 1).read_to_end(&mut data)?;
        Self::from_bytes(&data)
    }

    /// A standalone Mudlet XML module uses its filename for its installed name.
    pub fn from_xml(name: &str, data: &[u8]) -> io::Result<Self> {
        if !valid_component(name) || data.len() as u64 > MAX_FILE {
            return Err(invalid("invalid module name or XML size"));
        }
        let defs = definitions(str::from_utf8(data).map_err(invalid)?)?;
        Ok(Self::from_definitions(
            name.into(),
            BTreeMap::new(),
            BTreeMap::new(),
            defs,
        ))
    }

    /// Unpacks an archive in memory. Entry count, size of each file and total size are limited, and unsafe or
    /// duplicate paths are refused.
    pub fn from_bytes(data: &[u8]) -> io::Result<Self> {
        if data.len() as u64 > MAX_ARCHIVE {
            return Err(invalid("archive exceeds 48 MiB"));
        }
        let mut zip = ZipArchive::new(Cursor::new(data)).map_err(invalid)?;
        Self::parse_zip(&mut zip, false, true).map(|(package, _)| package)
    }

    /// Check all entries before review, retaining only the index for PNGs.
    pub fn from_large(file: File) -> io::Result<Self> {
        Self::from_file(file, true)
    }

    /// Open an archive whose digest matches one that was already reviewed.
    /// PNGs are not unpacked here. `LazyImages::read` still checks each one.
    pub fn from_reviewed(file: File) -> io::Result<Self> {
        Self::from_file(file, false)
    }

    fn from_file(file: File, check: bool) -> io::Result<Self> {
        let meta = file.metadata()?;
        if !meta.is_file() || meta.len() > MAX_LOCAL_ARCHIVE {
            return Err(invalid(format!(
                "expected a local archive up to {} MiB",
                MAX_LOCAL_ARCHIVE >> 20
            )));
        }
        let mut zip = ZipArchive::new(file).map_err(invalid)?;
        let (mut package, images) = Self::parse_zip(&mut zip, true, check)?;
        if !images.is_empty() {
            package.lazy = Some(LazyImages {
                archive: Arc::new(Mutex::new(zip)),
                images: Arc::new(images),
            });
        }
        Ok(package)
    }

    fn parse_zip<R: Read + Seek>(zip: &mut ZipArchive<R>, local: bool, check: bool) -> io::Result<(Self, ImageIndex)> {
        let max_entries = if local { MAX_LOCAL_ENTRIES } else { MAX_ENTRIES };
        if zip.len() > max_entries {
            return Err(invalid("too many archive entries"));
        }
        let mut files = BTreeMap::new();
        let mut remaining = MAX_TOTAL;
        let mut total = MAX_LOCAL_TOTAL;
        let mut images = ImageIndex::new();
        for i in 0..zip.len() {
            let entry = zip.by_index(i).map_err(invalid)?;
            let name = entry.name().map_err(invalid)?.into_owned();
            let path = name.strip_suffix('/').unwrap_or(&name);
            if entry.is_symlink() || !path.split('/').all(valid_component) {
                return Err(invalid(format!("unsafe archive path {name:?}")));
            }
            if entry.is_dir() {
                continue;
            }
            let size = entry.size();
            total = total
                .checked_sub(size)
                .ok_or_else(|| invalid(format!("expanded package exceeds {} GiB", MAX_LOCAL_TOTAL >> 30)))?;
            if local
                && name
                    .rsplit_once('.')
                    .is_some_and(|(_, ext)| ext.eq_ignore_ascii_case("png"))
            {
                if size > MAX_FILE {
                    return Err(invalid(format!("archive size limit exceeded at {name:?}")));
                }
                // Read through EOF for CRC validation, bounding malformed streams.
                if check && io::copy(&mut entry.take(size + 1), &mut io::sink())? != size {
                    return Err(invalid(format!("incorrect size for {name:?}")));
                }
                if images.insert(name, (i, size)).is_some() {
                    return Err(invalid("duplicate archive path"));
                }
            } else {
                read_member(&mut files, &mut remaining, name, size, entry)?;
            }
        }
        // Some exports zip the package directory itself. Strip exactly one
        // common wrapper after validating every entry, including size limits.
        if let Some((dir, _)) = files.keys().next().and_then(|s| s.split_once('/')) {
            let prefix = format!("{dir}/");
            if files.contains_key(&format!("{prefix}config.lua"))
                && files.keys().chain(images.keys()).all(|s| s.starts_with(&prefix))
            {
                images = images
                    .into_iter()
                    .map(|(path, value)| (path[prefix.len()..].to_owned(), value))
                    .collect();
                files = files
                    .into_iter()
                    .map(|(path, bytes)| (path[prefix.len()..].to_owned(), bytes))
                    .collect();
            }
        }
        let mut info = match files.get("config.lua") {
            Some(config) => metadata(str::from_utf8(config).map_err(invalid)?),
            None => BTreeMap::new(),
        };
        // Migrated forum posts use a generated config and sometimes store
        // the original attachment verbatim under the name package.xml.
        let forum_export = files.get("config.lua").is_some_and(|config| {
            str::from_utf8(config).is_ok_and(|text| {
                text.contains("This package was originally shared on the [Mudlet Forums]")
                    && text.contains("packages.mudlet.org")
            })
        });
        if forum_export && files.contains_key("package.xml") {
            if let Some(name) = info.get_mut("mpackage") {
                // Match the catalogue filename convention for slash-separated
                // titles. Never allow absolute, empty or traversal components.
                if name.contains('/') && name.split('/').all(valid_component) {
                    *name = name.replace('/', "_");
                }
            }
        }
        // Older Mudlet exports such as Vyzor use .trigger for the XML file.
        // Only consider these when no ordinary root XML document exists.
        let extension = if files.keys().any(|s| !s.contains('/') && s.ends_with(".xml")) {
            ".xml"
        } else {
            ".trigger"
        };
        let mut roots = files.keys().filter(|s| !s.contains('/') && s.ends_with(extension));
        let xml = roots.next().ok_or_else(|| invalid("missing root XML"))?;
        let name = info
            .get("mpackage")
            .cloned()
            .unwrap_or_else(|| xml.trim_end_matches(extension).into());
        if !valid_component(&name) {
            return Err(invalid("invalid package name"));
        }
        let preferred = format!("{name}{extension}");
        let xml = if info.contains_key("mpackage") && files.contains_key(&preferred) {
            &preferred
        } else if info.contains_key("mpackage") && files.contains_key("package.xml") {
            // The catalogue also distributes packages with root-level XML data files.
            "package.xml"
        } else if roots.next().is_some() {
            return Err(invalid("ambiguous root XML"));
        } else {
            xml
        };
        let defs = if forum_export && info.contains_key("mpackage") {
            if xml == "package.xml" && files[xml].starts_with(b"\x1f\x8b") {
                let defs = forum_tar(&mut files, remaining.min(total), max_entries - zip.len())?;
                if images.keys().any(|path| files.contains_key(path)) {
                    return Err(invalid("duplicate nested archive path"));
                }
                defs
            } else {
                forum_definitions(&files[xml], xml, &name)?
            }
        } else {
            definitions(str::from_utf8(&files[xml]).map_err(invalid)?)?
        };
        Ok((Self::from_definitions(name, info, files, defs), images))
    }

    fn from_definitions(
        name: String,
        info: BTreeMap<String, String>,
        files: BTreeMap<String, Vec<u8>>,
        defs: Definitions,
    ) -> Self {
        Self {
            name,
            info,
            scripts: defs.scripts,
            aliases: defs.aliases,
            keys: defs.keys,
            buttons: defs.buttons,
            triggers: defs.triggers,
            timers: defs.timers,
            skipped: defs.skipped,
            lazy: None,
            files,
        }
    }
}

/// The key and what follows the equals sign. Mist and Mudlet write a key that
/// is not a Lua name as `_G["two words"]`.
fn assignment(line: &str) -> Option<(String, &str)> {
    let Some(text) = line.trim_start().strip_prefix("_G[\"") else {
        let (key, value) = line.split_once('=')?;
        let key = key.trim();
        let plain = !key.is_empty() && key.chars().all(|c| c.is_ascii_alphanumeric() || c == '_');
        return plain.then(|| (key.to_owned(), value));
    };
    let mut escaped = false;
    let end = text.find(|c| {
        let found = c == '"' && !escaped;
        escaped = c == '\\' && !escaped;
        found
    })?;
    let value = text[end + 1..].strip_prefix(']')?.trim_start().strip_prefix('=')?;
    Some((quoted(&format!("\"{}\"", &text[..end]))?, value))
}

// The literal string forms used by package exporters, nothing computed. Only
// a long bracket value can continue over several lines.
pub fn metadata(source: &str) -> BTreeMap<String, String> {
    let mut info = BTreeMap::new();
    let mut rest = source;
    // The next closing bracket, and where the text after it goes on if it
    // ends its line. Kept so that many unclosed values cost one search.
    let mut close: Option<(usize, Option<usize>)> = None;
    while !rest.is_empty() {
        let base = source.len() - rest.len();
        let (line, mut next) = rest.split_once('\n').unwrap_or((rest, ""));
        if let Some((key, raw)) = assignment(line) {
            let value = raw.trim();
            let text = if value.starts_with("[[") {
                let start = base + line.len() - raw.trim_start().len() + 2;
                let (end, after) = match close {
                    Some(known) if known.0 >= start => known,
                    _ => source[start..].find("]]").map_or((usize::MAX, None), |at| {
                        let tail = &source[start + at + 2..];
                        let (rest, after) = tail.split_once('\n').unwrap_or((tail, ""));
                        (start + at, rest.trim().is_empty().then_some(source.len() - after.len()))
                    }),
                };
                close = Some((end, after));
                after.map(|after| {
                    next = &source[after..];
                    let text = source[start..end].replace("\r\n", "\n");
                    // Lua drops a line break right after the opening bracket.
                    text.strip_prefix('\n').map(str::to_owned).unwrap_or(text)
                })
            } else {
                quoted(value)
            };
            if let Some(text) = text {
                info.insert(key, text);
            }
        }
        rest = next;
    }
    info
}

// A whole quoted string with the common escapes. Others are kept as written.
fn quoted(value: &str) -> Option<String> {
    let quote = value.chars().next().filter(|c| matches!(c, '\'' | '"'))?;
    let mut out = String::new();
    let mut chars = value[1..].chars();
    while let Some(c) = chars.next() {
        match c {
            c if c == quote => return chars.as_str().is_empty().then_some(out),
            '\\' => match chars.next()? {
                'n' => out.push('\n'),
                't' => out.push('\t'),
                'r' => out.push('\r'),
                c @ ('\\' | '"' | '\'') => out.push(c),
                // Three digits, as Mudlet writes control characters.
                c if c.is_ascii_digit() => {
                    let digits: String = std::iter::once(c).chain(chars.by_ref().take(2)).collect();
                    match digits.parse::<u8>() {
                        Ok(code) if digits.len() == 3 && code.is_ascii() => out.push(code.into()),
                        _ => out.extend(["\\", digits.as_str()]),
                    }
                }
                c => out.extend(['\\', c]),
            },
            c => out.push(c),
        }
    }
    None
}

fn child_text(node: Node<'_, '_>, tag: &str) -> String {
    let value: String = node
        .children()
        .find(|n| n.has_tag_name(tag))
        .map(|n| n.children().filter(Node::is_text).filter_map(|t| t.text()).collect())
        .unwrap_or_default();
    if tag != "script"
        || !value.contains('\u{fffc}')
        || !node
            .document()
            .root_element()
            .attribute("version")
            .and_then(|v| v.parse::<f64>().ok())
            .is_some_and(|v| v > 1.0)
    {
        return value;
    }
    // XMLimport::readScriptElement decodes the version 1.001 control pictures.
    let mut chars = value.chars().peekable();
    let mut code = String::with_capacity(value.len());
    while let Some(c) = chars.next() {
        if c == '\u{fffc}' {
            let byte = match chars.peek().copied() {
                Some(p @ ('\u{2400}'..='\u{2408}' | '\u{240b}' | '\u{240c}' | '\u{240e}'..='\u{241f}')) => {
                    Some((p as u32 - 0x2400) as u8)
                }
                Some('\u{2421}') => Some(127),
                _ => None,
            };
            if let Some(byte) = byte {
                chars.next();
                code.push(char::from(byte));
                continue;
            }
        }
        code.push(c);
    }
    code
}

#[derive(Default)]
struct Definitions {
    scripts: Vec<Script>,
    aliases: Vec<Alias>,
    keys: Vec<Key>,
    buttons: Vec<Button>,
    triggers: Vec<Trigger>,
    timers: Vec<Timer>,
    skipped: Vec<String>,
}

// Mudlet XMLexport::writeTimer stores the interval as a QTime.
fn interval(text: &str) -> Option<u64> {
    let text = text.trim();
    let (clock, ms) = match text.split_once('.') {
        Some((clock, fraction)) if fraction.len() == 3 => (clock, fraction),
        Some(_) => return None,
        None => (text, "000"),
    };
    let mut fields = clock.split(':');
    let number = |field: &str| {
        if !field.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        field.parse::<u64>().ok()
    };
    let h = number(fields.next()?)?;
    let m = number(fields.next()?)?;
    let s = number(fields.next()?)?;
    if fields.next().is_some() || h >= 24 || m >= 60 || s >= 60 {
        return None;
    }
    let total = ((h * 60 + m) * 60 + s) * 1000 + number(ms)?;
    (total > 0).then_some(total)
}

// XMLexport::remapAnsiToColorNumber writes legacy FGnBGn. The editor's
// internal ANSI spelling is also seen in hand-authored packages.
fn color_pattern(text: &str) -> Option<Pattern> {
    let (fg, bg) = if let Some(legacy) = text.strip_prefix("FG") {
        let (fg, bg) = legacy.split_once("BG")?;
        let channel = |s: &str| match s.parse::<i32>().ok()? {
            -2 | -1 => Some(-1),
            0 => Some(-2),
            n @ 1..=16 => Some((n - 1) / 2 + if n % 2 == 1 { 8 } else { 0 }),
            n @ 17..=255 => Some(n),
            _ => None,
        };
        (channel(fg)?, channel(bg)?)
    } else {
        let (fg, bg) = text
            .strip_prefix("ANSI_COLORS_F{")?
            .strip_suffix('}')?
            .split_once("}_B{")?;
        let channel = |s: &str| match s {
            "DEFAULT" => Some(-2),
            "IGNORE" => Some(-1),
            _ => s.parse::<u8>().ok().map(i32::from),
        };
        (channel(fg)?, channel(bg)?)
    };
    ((fg, bg) != (-1, -1)).then_some(Pattern::Color(fg, bg))
}

fn trigger_patterns(node: Node<'_, '_>) -> Result<Vec<Pattern>, &'static str> {
    if node.attribute("isTempTrigger") == Some("yes") {
        return Err("isTempTrigger");
    }
    let list = |tag: &str| node.children().find(|n| n.has_tag_name(tag));
    let codes = list("regexCodeList").ok_or("missing patterns")?;
    let kinds = list("regexCodePropertyList").ok_or("missing pattern types")?;
    let mut kinds = kinds.children().filter(Node::is_element);
    let mut patterns = Vec::new();
    let mut blank = false;
    for code in codes.children().filter(Node::is_element) {
        let kind = kinds.next().ok_or("missing pattern type")?;
        if !kind.has_tag_name("integer") || !code.has_tag_name("string") {
            return Err("invalid pattern list");
        }
        let text: String = code.children().filter(Node::is_text).filter_map(|n| n.text()).collect();
        let kind = kind.text().unwrap_or_default().trim();
        // TTrigger::setRegexCodeList leaves these out and keeps the others.
        if text.bytes().all(|b| b == b'\n') && kind != "7" {
            blank = true;
            continue;
        }
        // TTrigger.h REGEX_* values. Skip the entire trigger on an unknown kind.
        patterns.push(match kind {
            "0" => Pattern::Substring(text),
            "1" => Pattern::Regex(text),
            "2" => Pattern::Begin(text),
            "3" => Pattern::Exact(text),
            "4" => Pattern::LuaCondition(text),
            "5" => {
                if node.attribute("isMultiline") != Some("yes") || patterns.is_empty() {
                    return Err("line spacer requires a preceding multiline condition");
                }
                let count = text
                    .trim()
                    .parse::<u32>()
                    .ok()
                    .filter(|n| *n <= 1024)
                    .ok_or("invalid line spacer")?;
                Pattern::Spacer(count)
            }
            "6" => color_pattern(&text).ok_or("invalid colour pattern")?,
            "7" => Pattern::Prompt,
            _ => return Err("unsupported pattern type"),
        });
    }
    if kinds.next().is_none() && patterns.is_empty() && blank {
        return Err("empty pattern");
    }
    if patterns.is_empty() || kinds.next().is_some() {
        return Err("invalid pattern count");
    }
    // The legacy isColorTrigger checkbox can survive an edit to a text
    // rule. Mudlet dispatches by the pattern kinds in regexCodePropertyList.
    Ok(patterns)
}

// Walk folders in document order. Never promote a child of an unsupported
// trigger or offset timer to an independent, always-active definition.
fn automation(section: Node<'_, '_>, defs: &mut Definitions, budget: &mut usize) -> io::Result<()> {
    if section.ancestors().any(|n| n.attribute("isActive") == Some("no")) {
        return Ok(());
    }
    let trigger = section.has_tag_name("TriggerPackage");
    let (tag, folder) = if trigger {
        ("Trigger", "TriggerGroup")
    } else {
        ("Timer", "TimerGroup")
    };
    let mut pending = vec![(section, Vec::<String>::new(), None, 0usize)];
    while let Some((node, groups, parent, depth)) = pending.pop() {
        if node != section && node.attribute("isActive") != Some("yes") {
            continue;
        }
        if depth > MAX_GROUPS + 1 {
            return Err(invalid("automation groups nested too deeply"));
        }
        // A TriggerGroup can have its own pattern, action and filter.
        // Keep it as an actual parent trigger, including when its condition
        // is malformed so the children are never promoted to root rules.
        let patterned = node.children().any(|c| {
            (c.has_tag_name("regexCodeList") || c.has_tag_name("regexCodePropertyList"))
                && c.children().any(|n| n.is_element())
        });
        if node == section || (node.has_tag_name(folder) && !(trigger && patterned)) {
            let mut groups = groups;
            if node != section {
                let name = child_text(node, "name");
                if (!trigger && parent.is_some()) || node.attribute("isOffsetTimer") == Some("yes") || patterned {
                    defs.skipped.push(format!("{folder} {name}: conditional group"));
                    continue;
                }
                if groups.len() >= MAX_GROUPS {
                    return Err(invalid("automation groups nested too deeply"));
                }
                groups.push(name);
            }
            // Bound memory even if many definitions share long folder paths.
            let cost = groups
                .iter()
                .map(|g| g.len() + std::mem::size_of::<String>())
                .sum::<usize>();
            for item in node
                .children()
                .rev()
                .filter(|n| n.has_tag_name(tag) || n.has_tag_name(folder))
            {
                *budget = budget
                    .checked_sub(cost)
                    .ok_or_else(|| invalid("automation group paths too large"))?;
                pending.push((item, groups.clone(), parent, depth + 1));
            }
            continue;
        }
        let name = child_text(node, "name");
        let code = child_text(node, "script");
        let command = child_text(node, "command");
        let children = node
            .children()
            .rev()
            .filter(|n| n.has_tag_name(tag) || n.has_tag_name(folder));
        let index;
        if trigger {
            index = defs.triggers.len();
            let filter = node.attribute("isFilterTrigger") == Some("yes");
            // Mudlet XMLexport spells this tag "conditonLineDelta".
            let line_delta = if node.attribute("isMultiline") == Some("yes") {
                let key = if node.children().any(|n| n.has_tag_name("conditonLineDelta")) {
                    "conditonLineDelta"
                } else {
                    "conditionLineDelta"
                };
                let text = child_text(node, key);
                match text.trim() {
                    "" => Some(0),
                    value => match value.parse::<u32>() {
                        Ok(delta @ 0..=1024) => Some(delta),
                        _ => {
                            defs.skipped
                                .push(format!("Trigger {name}: invalid condition line delta"));
                            continue;
                        }
                    },
                }
            } else {
                None
            };
            let stay_open = match child_text(node, "mStayOpen").trim() {
                "" => 0,
                value => match value.parse::<u32>() {
                    Ok(count) => count,
                    Err(_) => {
                        defs.skipped.push(format!("Trigger {name}: invalid stay-open count"));
                        continue;
                    }
                },
            };
            let colorizer = if node.attribute("isColorizerTrigger") == Some("yes") {
                let channel = |tag, default| {
                    let text = child_text(node, tag);
                    match text.trim() {
                        "" => Some(Some(default)),
                        "transparent" => Some(None),
                        value => {
                            let digits = value.strip_prefix('#')?;
                            if digits.len() != 6 || !digits.is_ascii() {
                                return None;
                            }
                            let byte = |i| u8::from_str_radix(&digits[i..i + 2], 16).ok();
                            Some(Some([byte(0)?, byte(2)?, byte(4)?]))
                        }
                    }
                };
                let (Some(fg), Some(bg)) = (channel("mFgColor", [255, 0, 0]), channel("mBgColor", [255, 255, 0]))
                else {
                    defs.skipped.push(format!("Trigger {name}: invalid colourizer colour"));
                    continue;
                };
                Some([fg, bg])
            } else {
                None
            };
            match trigger_patterns(node) {
                Ok(patterns) => defs.triggers.push(Trigger {
                    group: node.has_tag_name(folder),
                    parent,
                    filter,
                    sound: (node.attribute("isSoundTrigger") == Some("yes"))
                        .then(|| child_text(node, "mSoundFile").replace('\\', "/"))
                        .filter(|name| !name.trim().is_empty()),
                    stay_open,
                    colorizer,
                    line_delta,
                    name,
                    code,
                    groups,
                    patterns,
                    command: if node.children().any(|n| n.has_tag_name("mCommand")) {
                        child_text(node, "mCommand")
                    } else {
                        command
                    },
                    match_all: node.attribute("isPerlSlashGOption") == Some("yes"),
                }),
                Err(reason) => {
                    defs.skipped.push(format!("Trigger {name}: {reason}"));
                    continue;
                }
            }
        } else if (parent.is_none() && node.attribute("isOffsetTimer") == Some("yes"))
            || node.attribute("isTempTimer") == Some("yes")
        {
            defs.skipped
                .push(format!("Timer {name}: orphan offset or temporary timer"));
            continue;
        } else if let Some(interval_ms) = interval(&child_text(node, "time")) {
            index = defs.timers.len();
            defs.timers.push(Timer {
                parent,
                name,
                groups,
                code,
                command,
                interval_ms,
            });
        } else {
            defs.skipped.push(format!("Timer {name}: invalid or zero interval"));
            continue;
        }
        for child in children {
            pending.push((child, Vec::new(), Some(index), depth + 1));
        }
    }
    Ok(())
}

// Some forum migrations used the original compressed attachment as package.xml.
// Read exactly one layer in memory. Keep the original bytes available to scripts.
fn forum_tar(files: &mut BTreeMap<String, Vec<u8>>, mut remaining: u64, max_entries: usize) -> io::Result<Definitions> {
    let attachment = files.remove("package.xml").unwrap();
    // Bound the entire stream including headers and padding. Drain it through
    // the gzip checksum, even when the tar reader reaches an end marker early.
    let mut stream = flate2::read::MultiGzDecoder::new(attachment.as_slice()).take(remaining + 1);
    let mut archive = tar::Archive::new(&mut stream);
    let mut roots = Vec::new();
    for (index, item) in archive.entries()?.raw(true).enumerate() {
        if index >= max_entries {
            return Err(invalid("too many archive entries"));
        }
        let entry = item?;
        let kind = entry.header().entry_type();
        let name = String::from_utf8(entry.path_bytes().into_owned()).map_err(invalid)?;
        let path = if kind.is_dir() {
            name.trim_end_matches('/')
        } else {
            &name
        };
        if !path.split('/').all(valid_component) || path == "package.xml" {
            return Err(invalid("unsafe nested archive path"));
        }
        if kind.is_dir() && entry.size() == 0 {
            continue;
        }
        if !kind.is_file() {
            return Err(invalid("unsupported nested tar entry"));
        }
        if !name.contains('/') && name.ends_with(".xml") {
            roots.push(name.clone());
        }
        read_member(files, &mut remaining, name, entry.size(), entry)?;
    }
    let mut buf = [0; 8192];
    loop {
        let n = stream.read(&mut buf)?;
        if n == 0 {
            break;
        }
        if buf[..n].iter().any(|b| *b != 0) {
            return Err(invalid("trailing nested archive data"));
        }
    }
    if stream.limit() == 0 {
        return Err(invalid("nested archive size limit exceeded"));
    }
    files.insert("package.xml".into(), attachment);
    if roots.is_empty() {
        return Err(invalid("missing nested root XML"));
    }
    // Parse every root in lexical order, appending to one index space so
    // nested triggers, timers and buttons refer to their own document.
    roots.sort();
    let mut defs = Definitions::default();
    let mut budget = XmlBudget::new();
    for root in roots {
        append_document(
            str::from_utf8(&files[&root]).map_err(invalid)?,
            false,
            &mut defs,
            &mut budget,
        )?;
    }
    Ok(defs)
}

fn forum_definitions(bytes: &[u8], filename: &str, name: &str) -> io::Result<Definitions> {
    if bytes.starts_with(b"\x1f\x8b") || bytes.starts_with(b"7z\xbc\xaf\x27\x1c") {
        return Err(invalid("nested archive in place of package XML"));
    }
    let text = str::from_utf8(bytes).map_err(invalid)?;
    if filename == "package.xml" && !text.contains('\0') {
        let first = text
            .lines()
            .map(str::trim)
            .find(|line| !line.is_empty() && !line.starts_with("--"));
        if first.is_some_and(|line| {
            line.starts_with("local ") && line.contains(" = require ")
                || line.split_once(" = ").is_some_and(|(id, rhs)| {
                    !id.is_empty()
                        && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
                        && rhs.strip_prefix(id) == Some(" or {}")
                })
        }) {
            // As with a <script> body, the Lua compiler validates syntax at install.
            return Ok(Definitions {
                scripts: vec![Script {
                    name: name.into(),
                    code: text.into(),
                    events: vec![],
                }],
                ..Definitions::default()
            });
        }
    }
    definitions_with_repair(text, true)
}

fn definitions(xml: &str) -> io::Result<Definitions> {
    definitions_with_repair(xml, false)
}

struct XmlBudget {
    nodes: u32,
    groups: usize,
}

impl XmlBudget {
    fn new() -> Self {
        Self {
            nodes: 200_000,
            groups: MAX_FILE as usize,
        }
    }
}

fn definitions_with_repair(xml: &str, forum_export: bool) -> io::Result<Definitions> {
    let mut defs = Definitions::default();
    append_document(xml, forum_export, &mut defs, &mut XmlBudget::new())?;
    Ok(defs)
}

// Store actions in document order, with parents preceding every menu entry.
// Skip whole disabled branches, including any scripts below them.
fn button_children(
    parent_node: Node<'_, '_>,
    parent: Option<usize>,
    buttons: &mut Vec<Button>,
    depth: usize,
) -> io::Result<()> {
    for node in parent_node
        .children()
        .filter(|n| n.is_element() && n.attribute("isActive") != Some("no"))
    {
        let group = node.has_tag_name("ActionGroup");
        if !group && (parent.is_none() || !node.has_tag_name("Action")) {
            continue;
        }
        if depth > 64 || buttons.len() >= 512 {
            return Err(invalid("too many actions or action levels"));
        }
        let idx = buttons.len();
        let number = |tag| child_text(node, tag).parse::<u32>().unwrap_or(0);
        // Mudlet's editor offers 0 to 99, and an offset below that.
        let columns = number("buttonColumn").min(99);
        let toggle = !group && node.attribute("isPushButton") == Some("yes");
        buttons.push(Button {
            group,
            name: child_text(node, "name"),
            parent,
            code: child_text(node, "script"),
            up: child_text(node, "commandButtonUp"),
            down: child_text(node, "commandButtonDown"),
            css: child_text(node, "css"),
            location: match child_text(node, "location").as_str() {
                "2" => 1,
                "3" => 2,
                "4" => 3,
                _ => 0,
            },
            vertical: child_text(node, "orientation") == "1",
            columns,
            offset: number("buttonFillerOffset").min(columns.max(1) - 1),
            rotation: number("buttonRotation").min(2) as u8,
            toggle,
            checked: toggle && child_text(node, "mButtonState") == "2",
        });
        if group {
            button_children(node, Some(idx), buttons, depth + 1)?;
        }
    }
    Ok(())
}

fn append_document(xml: &str, forum_export: bool, defs: &mut Definitions, budget: &mut XmlBudget) -> io::Result<()> {
    // Mudlet exports a bare marker. Remove only that exact declaration in
    // the prolog, preserving the XML declaration and comments for validation.
    // Leave DTD parsing disabled, including for external and internal subsets.
    const MARKER: &str = "<!DOCTYPE MudletPackage>";
    let mut rest = xml.trim_start_matches('\u{feff}').trim_start();
    if rest.starts_with("<?xml ") {
        if let Some((_, after)) = rest.split_once("?>") {
            rest = after.trim_start();
        }
    }
    while let Some(comment) = rest.strip_prefix("<!--") {
        let Some((_, after)) = comment.split_once("-->") else {
            break;
        };
        rest = after.trim_start();
    }
    let cleaned;
    let input = if let Some(after) = rest.strip_prefix(MARKER) {
        cleaned = format!("{}{after}", &xml[..xml.len() - rest.len()]);
        &cleaned
    } else {
        xml
    };
    if !mud_core::xml_cost::affordable(input) {
        return Err(invalid("too many XML attributes or namespaces"));
    }
    let parsed = Document::parse_with_options(
        input,
        ParsingOptions {
            nodes_limit: budget.nodes,
            ..Default::default()
        },
    );
    // Some old exports omitted </Script> between two adjacent scripts.
    // Retry once only for an unambiguous boundary and validate the whole
    // repaired document with the same restricted parser.
    if let Err(roxmltree::Error::UnexpectedCloseTag(expected, actual, _)) = &parsed {
        if forum_export && expected == "Script" && actual == "ScriptPackage" {
            let mut candidates = xml.match_indices("</script>").filter_map(|(i, tag)| {
                let end = i + tag.len();
                xml[end..].trim_start().starts_with("<Script isActive=").then_some(end)
            });
            if let (Some(end), None) = (candidates.next(), candidates.next()) {
                let mut repaired = xml.to_owned();
                repaired.insert_str(end, "</Script>");
                return append_document(&repaired, false, defs, budget);
            }
        }
    }
    let doc = parsed.map_err(invalid)?;
    let root = doc.root_element();
    if !root.has_tag_name("MudletPackage") {
        return Err(invalid("expected MudletPackage XML"));
    }
    budget.nodes = budget
        .nodes
        .checked_sub(doc.descendants().count() as u32)
        .ok_or_else(|| invalid("too many XML nodes"))?;
    let budget = &mut budget.groups;
    for section in root.children().filter(Node::is_element) {
        let tag = match section.tag_name().name() {
            "TriggerPackage" | "TimerPackage" => {
                automation(section, defs, budget)?;
                continue;
            }
            "ActionPackage" => {
                button_children(section, None, &mut defs.buttons, 0)?;
                continue;
            }
            "ScriptPackage" => "Script",
            "AliasPackage" => "Alias",
            "KeyPackage" => "Key",
            _ => continue,
        };
        // Mudlet executes a script folder's own initializer before any
        // children. Preserve document order and skip purely structural folders.
        // Walk elements in document order. Rechecking every ancestor of every script
        // makes a deeply nested set of script folders quadratic.
        if root.attribute("isActive") == Some("no") {
            continue;
        }
        let group_tag = if tag == "Key" { "KeyGroup" } else { "AliasGroup" };
        // The folders around the current element: where each ends, and its name.
        let mut open: Vec<(usize, String)> = Vec::new();
        let mut blocked_until = 0;
        for node in section.descendants().filter(Node::is_element) {
            if node.range().start < blocked_until {
                continue;
            }
            while open.last().is_some_and(|(end, _)| *end <= node.range().start) {
                open.pop();
            }
            if node.attribute("isActive") == Some("no") {
                blocked_until = node.range().end;
                continue;
            }
            if node.has_tag_name(group_tag) {
                open.push((node.range().end, child_text(node, "name")));
            }
            if !(node.has_tag_name(tag) || (tag == "Script" && node.has_tag_name("ScriptGroup"))) {
                continue;
            }
            let name = child_text(node, "name");
            let code = child_text(node, "script");
            if tag == "Script" {
                let events: Vec<String> = node
                    .children()
                    .filter(|n| n.has_tag_name("eventHandlerList"))
                    .flat_map(|list| list.children())
                    .filter(|n| n.has_tag_name("string"))
                    .filter_map(|n| n.text().map(String::from))
                    .collect();
                if node.has_tag_name("ScriptGroup") && code.trim().is_empty() && events.is_empty() {
                    continue;
                }
                defs.scripts.push(Script { name, code, events });
            } else {
                if open.len() > MAX_GROUPS {
                    return Err(invalid("automation groups nested too deeply"));
                }
                let mut groups = Vec::with_capacity(open.len());
                for (_, group) in &open {
                    *budget = budget
                        .checked_sub(group.len() + std::mem::size_of::<String>())
                        .ok_or_else(|| invalid("automation group paths too large"))?;
                    groups.push(group.clone());
                }
                if tag == "Key" {
                    let number = |field| child_text(node, field).trim().parse::<i32>().unwrap_or(0);
                    defs.keys.push(Key {
                        groups,
                        name,
                        code,
                        // XMLimport uses QString::toInt (zero for malformed input or
                        // overflow), then TKey maps integers outside Qt's range to unknown.
                        key_code: match number("keyCode") {
                            code @ 0..=0x01ff_ffff => code,
                            _ => 0x01ff_ffff,
                        },
                        modifiers: number("keyModifier"),
                        command: child_text(node, "command"),
                    });
                    continue;
                }
                defs.aliases.push(Alias {
                    groups,
                    name,
                    code,
                    regex: child_text(node, "regex"),
                    command: child_text(node, "command"),
                });
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use zip::{write::SimpleFileOptions, CompressionMethod, ZipWriter};

    #[test]
    fn deep_script_groups_resume_at_the_first_active_sibling() {
        let xml = format!(
            "<MudletPackage><ScriptPackage>{}<ScriptGroup isActive='no'><Script><name>blocked</name></Script></ScriptGroup>\
            <Script><name>inner</name></Script>{}<Script><name>outer</name></Script></ScriptPackage></MudletPackage>",
            "<ScriptGroup>".repeat(8000),
            "</ScriptGroup>".repeat(8000)
        );
        let package = Package::from_xml("deep", xml.as_bytes()).unwrap();
        let names: Vec<_> = package.scripts.iter().map(|s| s.name.as_str()).collect();
        assert_eq!(names, ["inner", "outer"]);
    }

    #[test]
    fn rejects_excessive_folder_nesting_before_dispatch() {
        for tag in ["Alias", "Trigger", "Timer", "Key"] {
            let open = format!(r#"<{tag}Group isActive="yes">"#).repeat(MAX_GROUPS + 1);
            let close = format!("</{tag}Group>").repeat(MAX_GROUPS + 1);
            let xml = format!(
                r#"<MudletPackage><{tag}Package>{open}<{tag} isActive="yes"/>{close}</{tag}Package></MudletPackage>"#
            );
            assert!(definitions(&xml).is_err(), "{tag}");
        }
    }

    fn archive(entries: &[(&str, &[u8])]) -> Vec<u8> {
        let mut out = ZipWriter::new(Cursor::new(Vec::new()));
        for (name, bytes) in entries {
            out.start_file(
                *name,
                SimpleFileOptions::default().compression_method(CompressionMethod::Deflated),
            )
            .unwrap();
            out.write_all(bytes).unwrap();
        }
        out.finish().unwrap().into_inner()
    }

    #[test]
    fn local_artwork_is_indexed_and_checked_before_use() {
        fn open(data: &[u8], parse: fn(File) -> io::Result<Package>) -> io::Result<Package> {
            let path = std::env::temp_dir().join(format!("mud-artwork-{}.zip", std::process::id()));
            let mut file = File::options().create_new(true).read(true).write(true).open(&path)?;
            file.write_all(data)?;
            let result = parse(file);
            std::fs::remove_file(path)?;
            result
        }
        fn load(data: &[u8]) -> io::Result<Package> {
            open(data, Package::from_large)
        }
        fn shared<T: Send + Sync>() {}
        shared::<LazyImages>();
        let mut data = archive(&[
            ("outer/config.lua", b"mpackage = 'Demo'"),
            ("outer/Demo.xml", b"<MudletPackage/>"),
            ("outer/ui/image.PNG", b"example"),
        ]);
        assert_eq!(Package::from_bytes(&data).unwrap().files["ui/image.PNG"], b"example");
        let package = load(&data).unwrap();
        assert_eq!(package.files.len(), 2);
        let images = package.lazy.unwrap();
        assert_eq!(images.names().collect::<Vec<_>>(), ["ui/image.PNG"]);
        assert_eq!(images.size(), 7);
        assert_eq!(images.file_size("ui/image.PNG"), Some(7));
        assert!(images.read("outer/ui/image.PNG").is_err());
        assert_eq!(images.clone().read("ui/image.PNG").unwrap(), b"example");
        assert_eq!(images.read("ui/image.PNG").unwrap(), b"example");
        drop(images);
        let central = data.windows(4).rposition(|w| w == b"PK\x01\x02").unwrap();
        data[central + 16] ^= 1;
        assert!(load(&data).is_err(), "corrupt image CRC must fail review");
        let images = open(&data, Package::from_reviewed).unwrap().lazy.unwrap();
        assert_eq!(images.file_size("ui/image.PNG"), Some(7));
        assert!(
            images.read("ui/image.PNG").is_err(),
            "corrupt image CRC must fail on use"
        );
        assert!(load(&archive(&[("Demo.xml", b"<MudletPackage/>"), ("../escape.png", b"")])).is_err());
    }

    #[test]
    fn a_local_archive_may_have_two_gibibytes() {
        // Zeros without room on the disk. Only the size is looked at before the content.
        let refused = |size| {
            let path = std::env::temp_dir().join(format!("mud-size-{}.zip", std::process::id()));
            let mut options = File::options();
            let file = options.create_new(true).read(true).write(true).open(&path).unwrap();
            file.set_len(size).unwrap();
            let result = Package::from_reviewed(file).unwrap_err().to_string();
            std::fs::remove_file(path).unwrap();
            result
        };
        let message = "expected a local archive up to 2048 MiB";
        assert_ne!(refused(2048 << 20), message);
        assert_eq!(refused((2048 << 20) + 1), message);
    }

    #[test]
    fn ordered_active_definitions_and_assets() {
        let data = archive(&[
            ("config.lua", b"mpackage = [[Demo]]\nversion = '2'\nerror('never run')\nx = compute()"),
            ("Demo.xml", br#"<MudletPackage>
              <ScriptPackage>
                <Script isActive="yes"><name>Z</name><script>a &lt; b<![CDATA[ & c]]></script>
                   <eventHandlerList><string>sysLoadEvent</string><string>second</string></eventHandlerList>
                </Script>
                <ScriptGroup isActive="no"><Script isActive="yes"><name>blocked</name></Script></ScriptGroup>
                <ScriptGroup isActive="yes">
                  <Script isActive="no"><name>disabled</name></Script>
                  <Script isActive="yes"><name>A</name></Script>
                </ScriptGroup>
              </ScriptPackage>
              <AliasPackage><AliasGroup isActive="yes"><name>Navigation</name>
                <AliasGroup isActive="no"><Alias isActive="yes"><name>ignored</name></Alias></AliasGroup>
                <AliasGroup isActive="yes"><name>General</name>
                <Alias isActive="yes"><name>look</name><regex>^l$</regex><command>look</command><script>run()</script></Alias>
                <Alias isActive="no"/>
              </AliasGroup></AliasGroup></AliasPackage>
            </MudletPackage>"#),
            ("sub/icon.png", &[255, 0]),
        ]);
        let package = Package::from_bytes(&data).unwrap();
        assert_eq!(package.name, "Demo");
        assert_eq!(package.info["version"], "2");
        assert!(!package.info.contains_key("x"));
        assert_eq!(package.files["sub/icon.png"], [255, 0]);
        assert_eq!(package.scripts.len(), 2);
        assert_eq!(package.scripts[0].name, "Z");
        assert_eq!(package.scripts[0].code, "a < b & c");
        assert_eq!(package.scripts[0].events, ["sysLoadEvent", "second"]);
        assert_eq!(package.scripts[1].name, "A");
        assert_eq!(package.aliases.len(), 1);
        let alias = &package.aliases[0];
        assert_eq!(alias.groups, ["Navigation", "General"]);
        assert_eq!(alias.name, "look");
        assert_eq!(alias.regex, "^l$");
        assert_eq!(alias.command, "look");
        assert_eq!(alias.code, "run()");
    }

    #[test]
    fn rejects_unsafe_names() {
        for path in ["../escape", "/absolute", "a/../b", "C:/a", "a\\b", "a//b"] {
            let bytes = archive(&[("safe.xml", b"<MudletPackage/>"), (path, b"")]);
            assert!(Package::from_bytes(&bytes).is_err(), "{path}");
        }
        let bytes = archive(&[("safe.xml", b"<MudletPackage/>"), ("config.lua", b"mpackage = [[..]]")]);
        assert!(Package::from_bytes(&bytes).is_err());
    }

    // Windows opens a device for these names with any extension, and drops
    // trailing dots and spaces, so "package.xml." would alias "package.xml".
    #[test]
    fn rejects_names_windows_maps_to_devices_or_other_files() {
        for path in [
            "NUL",
            "CONIN$",
            "CONOUT$",
            "images/ConIn$ .txt",
            "conout$.log",
            "con.txt",
            "img/aux.png",
            "COM1",
            "lpt9.tar.gz",
            "COM\u{b9}.lua",
            "lpt\u{b2}",
            "a/Com\u{b3}.x.y",
            "package.xml.",
            "a /b.lua",
            "x. .",
        ] {
            let bytes = archive(&[("safe.xml", b"<MudletPackage/>"), (path, b"")]);
            assert!(Package::from_bytes(&bytes).is_err(), "{path}");
        }
        for path in [
            "console.lua",
            "conin.txt",
            "conout$extra",
            "abé",
            "com.txt",
            "COM10",
            "COM\u{b9}\u{b9}",
            "COM\u{2074}",
            "lpt0",
            "nul_/a",
            ".hidden",
            "a.b/c d.png",
        ] {
            let bytes = archive(&[("safe.xml", b"<MudletPackage/>"), (path, b"")]);
            assert!(Package::from_bytes(&bytes).is_ok(), "{path}");
        }
    }

    /// Work that grows with the square of the file takes minutes here.
    #[test]
    fn small_hostile_files_are_read_quickly() {
        let started = std::time::Instant::now();
        let root = b"<MudletPackage/>";
        let open = "a=[[\n".repeat(300_000);
        assert!(Package::from_bytes(&archive(&[("p.xml", root), ("config.lua", open.as_bytes())])).is_ok());
        let trailing = format!("{open}]] x\nversion = [[2]]\n");
        let package = Package::from_bytes(&archive(&[("p.xml", root), ("config.lua", trailing.as_bytes())])).unwrap();
        assert_eq!(package.info["version"], "2");
        for (section, tag) in [("AliasPackage", "Alias"), ("KeyPackage", "Key")] {
            let xml = format!(
                "<MudletPackage><{section}>{}{}</{section}></MudletPackage>",
                format!("<{tag} isActive=\"yes\">").repeat(80_000),
                format!("</{tag}>").repeat(80_000)
            );
            let _ = Package::from_xml("x", xml.as_bytes());
        }
        let names = |prefix: &str, n: usize| (0..n).map(|i| format!(" {prefix}{i}=\"u\"")).collect::<String>();
        for xml in [
            format!("<MudletPackage{}/>", names("a", 64_000)),
            format!(
                "<MudletPackage{}>{}</MudletPackage>",
                names("xmlns:a", 20_000),
                "<a xmlns=\"u\"/>".repeat(20_000)
            ),
        ] {
            let error = Package::from_xml("x", xml.as_bytes()).unwrap_err().to_string();
            assert!(error.contains("too many XML attributes"), "{error}");
        }
        assert!(started.elapsed().as_secs() < 20, "{:?}", started.elapsed());
    }

    #[test]
    fn folders_name_only_what_is_inside_them() {
        let alias = |name: &str| format!("<Alias isActive=\"yes\"><name>{name}</name></Alias>");
        let xml = format!(
            "<MudletPackage><AliasPackage><AliasGroup isActive=\"yes\"><name>A</name>{}\
            <AliasGroup isActive=\"yes\"><name>B</name>{}</AliasGroup>{}\
            <AliasGroup isActive=\"no\"><name>C</name>{}</AliasGroup>{}</AliasGroup>{}</AliasPackage></MudletPackage>",
            alias("1"),
            alias("2"),
            alias("3"),
            alias("4"),
            alias("5"),
            alias("6")
        );
        let package = Package::from_xml("x", xml.as_bytes()).unwrap();
        let found: Vec<_> = package
            .aliases
            .iter()
            .map(|a| format!("{}:{}", a.groups.join("/"), a.name))
            .collect();
        assert_eq!(found, ["A:1", "A/B:2", "A:3", "A:5", ":6"]);
    }

    #[test]
    fn larger_database_assets_have_a_separate_limit() {
        let database = vec![0; MAX_FILE as usize + 1];
        let bytes = archive(&[("maps.xml", b"<MudletPackage/>"), ("assets/map.DB", &database)]);
        let package = Package::from_bytes(&bytes).unwrap();
        assert_eq!(package.files["assets/map.DB"].len(), database.len());
        let bytes = archive(&[
            ("maps.xml", b"<MudletPackage/>"),
            ("map.sqlite", &vec![0; MAX_DATABASE as usize + 1]),
        ]);
        assert!(Package::from_bytes(&bytes)
            .unwrap_err()
            .to_string()
            .contains("size limit"));
    }

    #[test]
    fn rejects_oversized_expansion() {
        let bytes = archive(&[
            ("safe.xml", b"<MudletPackage/>"),
            ("lar\u{202e}ge", &vec![0; MAX_FILE as usize + 1]),
        ]);
        let error = Package::from_bytes(&bytes).unwrap_err().to_string();
        assert!(error.contains(r#"size limit exceeded at "lar\u{202e}ge""#), "{error}");
    }

    #[test]
    fn reads_active_timer_and_trigger_folders_in_document_order() {
        let xml=br#"<MudletPackage><TriggerPackage>
        <TriggerGroup isActive="yes"><name>Outer</name>
        <TriggerGroup isActive="no"><Trigger isActive="yes"><name>ignored</name></Trigger></TriggerGroup>
        <TriggerGroup isActive="yes"><name>Inner</name>
        <Trigger isActive="yes" isPerlSlashGOption="yes"><name>mixed</name>
        <script><![CDATA[if hp < 4 then run() end]]></script><mCommand>look</mCommand>
        <regexCodeList><string> a </string><string>^b</string><string>c</string><string>d</string><string/></regexCodeList>
        <regexCodePropertyList><integer>0</integer><integer>1</integer><integer>2</integer><integer>3</integer><integer>7</integer></regexCodePropertyList>
        </Trigger></TriggerGroup></TriggerGroup></TriggerPackage>
        <TimerPackage><TimerGroup isActive="yes"><name>Clock</name>
        <Timer isActive="yes"><name>first</name><command>sip</command><time>01:02:03.004</time></Timer>
        <Timer isActive="no"/><Timer isActive="yes"><name>second</name><time>00:00:01</time></Timer>
        </TimerGroup></TimerPackage></MudletPackage>"#;
        let package = Package::from_bytes(&archive(&[("demo.xml", xml)])).unwrap();
        assert!(package.skipped.is_empty());
        assert_eq!(package.triggers.len(), 1);
        let t = &package.triggers[0];
        assert_eq!(t.groups, ["Outer", "Inner"]);
        assert_eq!(t.command, "look");
        assert_eq!(t.code, "if hp < 4 then run() end");
        assert!(t.match_all);
        assert_eq!(
            t.patterns,
            [
                Pattern::Substring(" a ".into()),
                Pattern::Regex("^b".into()),
                Pattern::Begin("c".into()),
                Pattern::Exact("d".into()),
                Pattern::Prompt
            ]
        );
        assert_eq!(package.timers.len(), 2);
        assert_eq!(package.timers[0].interval_ms, 3_723_004);
        assert_eq!(package.timers[0].command, "sip");
        assert_eq!(package.timers[1].groups, ["Clock"]);
        assert_eq!(package.timers[1].name, "second");
    }

    #[test]
    fn nested_actions_keep_their_parent_or_are_skipped_with_it() {
        let pattern = r#"<regexCodeList><string>x</string></regexCodeList>
            <regexCodePropertyList><integer>0</integer></regexCodePropertyList>"#;
        let leaf = format!(r#"<Trigger isActive="yes">{pattern}</Trigger>"#);
        let timer = r#"<Timer isActive="yes"><time>00:00:01</time></Timer>"#;
        let defs = definitions(&format!(
            r#"<MudletPackage><TriggerPackage>
          <Trigger isActive="no">{pattern}{leaf}</Trigger>
          <Trigger isActive="yes" isTempTrigger="yes">{pattern}{leaf}</Trigger>
          <Trigger isActive="yes" isMultiline="yes" isFilterTrigger="yes"><mStayOpen>-1</mStayOpen>{pattern}{leaf}</Trigger>
          <Trigger isActive="yes" isFilterTrigger="yes">{pattern}
            <TriggerGroup isActive="yes"><name>Inner</name>{leaf}</TriggerGroup>
          </Trigger>{leaf}
        </TriggerPackage><TimerPackage>
          <Timer isActive="yes"><time>bad</time>{timer}</Timer>
          {timer}<Timer isActive="yes"><time>00:00:02</time>{timer}</Timer>
        </TimerPackage></MudletPackage>"#
        ))
        .unwrap();
        assert_eq!(defs.skipped.len(), 3);
        assert!(defs.triggers[0].filter);
        assert_eq!(defs.triggers[1].groups, ["Inner"]);
        assert_eq!(
            defs.triggers.iter().map(|t| t.parent).collect::<Vec<_>>(),
            [None, Some(0), None]
        );
        assert_eq!(
            defs.timers.iter().map(|t| t.parent).collect::<Vec<_>>(),
            [None, None, Some(1)]
        );
    }

    #[test]
    fn skips_whole_unsupported_rules_and_reports_why() {
        let defs = definitions(
            r#"<MudletPackage><TriggerPackage>
        <Trigger isActive="yes" isMultiline="yes"><name>multi</name><conditonLineDelta>1025</conditonLineDelta></Trigger>
        <Trigger isActive="yes"><name>colour</name>
        <regexCodeList><string>A</string><string>B</string></regexCodeList>
        <regexCodePropertyList><integer>1</integer><integer>6</integer></regexCodePropertyList>
        </Trigger></TriggerPackage>
        <TimerPackage><Timer isActive="yes" isOffsetTimer="yes"><name>delay</name><time>00:00:01.500</time></Timer>
        <Timer isActive="yes"><name>zero</name><time>00:00:00.000</time></Timer>
        </TimerPackage></MudletPackage>"#,
        )
        .unwrap();
        assert!(defs.triggers.is_empty() && defs.timers.is_empty());
        assert_eq!(defs.skipped.len(), 4);
        for (entry, reason) in defs.skipped.iter().zip([
            "invalid condition line delta",
            "invalid colour pattern",
            "offset",
            "zero interval",
        ]) {
            assert!(entry.contains(reason));
        }
        for invalid in ["24:00:00.000", "00:60:00", "00:00:60", "00:00:00.5", "00:00:-1"] {
            assert_eq!(interval(invalid), None);
        }
    }

    #[test]
    fn blank_trigger_patterns_are_left_out() {
        let defs = definitions(
            r#"<MudletPackage><TriggerPackage>
        <Trigger isActive="yes"><name>some</name>
        <regexCodeList><string/><string>rain</string><string></string></regexCodeList>
        <regexCodePropertyList><integer>0</integer><integer>3</integer><integer>1</integer></regexCodePropertyList></Trigger>
        <Trigger isActive="yes"><name>none</name>
        <regexCodeList><string/></regexCodeList>
        <regexCodePropertyList><integer>0</integer></regexCodePropertyList></Trigger>
        </TriggerPackage></MudletPackage>"#,
        )
        .unwrap();
        assert_eq!(defs.triggers.len(), 1);
        assert_eq!(defs.triggers[0].patterns, [Pattern::Exact("rain".into())]);
        assert_eq!(defs.skipped.len(), 1);
        assert!(defs.skipped[0].contains("none") && defs.skipped[0].contains("empty pattern"));
    }

    #[test]
    fn legacy_trigger_or_wrapped_package_preserves_relative_resources() {
        let xml = b"<!DOCTYPE MudletPackage><MudletPackage><ScriptPackage><Script><name>boot</name><script>run()</script></Script></ScriptPackage></MudletPackage>";
        for (dir, ext) in [("", "trigger"), ("demo/", "xml")] {
            let bytes = archive(&[
                (&format!("{dir}config.lua"), b"mpackage = 'demo'"),
                (&format!("{dir}demo.{ext}"), xml),
                (&format!("{dir}icons/hi.png"), b"icon"),
            ]);
            let package = Package::from_bytes(&bytes).unwrap();
            assert_eq!(package.name, "demo");
            assert_eq!(package.scripts[0].code, "run()");
            assert_eq!(package.files["icons/hi.png"], b"icon");
        }
        for other in ["other/data", "root.txt", "demo/../escape"] {
            let bytes = archive(&[
                ("demo/config.lua", b"mpackage = 'demo'"),
                ("demo/demo.xml", xml),
                (other, b""),
            ]);
            assert!(Package::from_bytes(&bytes).is_err());
        }
        let bytes = archive(&[("demo.xml", b"bad"), ("demo.trigger", xml)]);
        assert!(Package::from_bytes(&bytes).is_err());
        let bytes = archive(&[("x.trigger", xml), ("y.trigger", xml)]);
        assert!(Package::from_bytes(&bytes).is_err());
    }

    #[test]
    fn catalogue_marker_and_root_with_auxiliary_data() {
        let xml = br#"<?xml version="1.0" encoding="UTF-8"?>
<!-- author -->
<!DOCTYPE MudletPackage><MudletPackage/>"#;
        Package::from_xml("Demo", xml).unwrap();
        let files = archive(&[
            ("config.lua", b"mpackage = [[Demo]]"),
            ("package.xml", xml),
            ("data.xml", b"<data/>"),
        ]);
        assert_eq!(Package::from_bytes(&files).unwrap().name, "Demo");
        for bad in [
            "<!DOCTYPE MudletPackage SYSTEM 'other'><MudletPackage/>",
            "<!DOCTYPE MudletPackage [<!ENTITY x 'demo'>]><MudletPackage>&x;</MudletPackage>",
            "<!DOCTYPE MudletPackage><!DOCTYPE MudletPackage><MudletPackage/>",
        ] {
            assert!(Package::from_xml("Demo", bad.as_bytes()).is_err());
        }
    }

    fn tar_gzip(entries: &[(&str, &[u8], tar::EntryType)]) -> Vec<u8> {
        let gzip = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
        let mut tar = tar::Builder::new(gzip);
        for &(path, data, kind) in entries {
            let mut header = tar::Header::new_ustar();
            // Set paths verbatim so the rejection tests include traversal names.
            header.as_mut_bytes()[..path.len()].copy_from_slice(path.as_bytes());
            header.set_size(data.len() as u64);
            header.set_entry_type(kind);
            header.set_cksum();
            tar.append(&header, data).unwrap();
        }
        tar.into_inner().unwrap().finish().unwrap()
    }

    #[test]
    fn migrated_tar_combines_roots_and_keeps_resources() {
        use tar::EntryType::{Directory, Regular};
        let first = br#"<MudletPackage><ActionPackage>
            <ActionGroup><name>First</name><Action><name>Left</name></Action></ActionGroup>
        </ActionPackage></MudletPackage>"#;
        let second = br#"<MudletPackage><ActionPackage>
            <ActionGroup><name>Second</name><Action><name>Right</name></Action></ActionGroup>
        </ActionPackage></MudletPackage>"#;
        let data = tar_gzip(&[
            ("z.xml", second, Regular),
            ("a.xml", first, Regular),
            ("images/", b"", Directory),
            ("images/icon", b"image", Regular),
            ("maps/data.xml", b"resource", Regular),
        ]);
        let package = Package::from_bytes(&forum_archive("demo", &data)).unwrap();
        assert_eq!(package.buttons[0].name, "First");
        assert_eq!(package.buttons[1].parent, Some(0));
        assert_eq!(package.buttons[3].name, "Right");
        assert_eq!(package.buttons[3].parent, Some(2));
        assert_eq!(package.files["images/icon"], b"image");
        assert_eq!(package.files["package.xml"], data);
        assert!(Package::from_bytes(&archive(&[("package.xml", &data)])).is_err());
    }

    #[test]
    fn migrated_tar_rejects_unsafe_entries_and_incomplete_documents() {
        use tar::EntryType::{Link, Regular, Symlink};
        let xml = b"<MudletPackage/>";
        for extra in [
            ("../escape", b"bad".as_slice(), Regular),
            ("/absolute", b"", Regular),
            ("file", b"", Symlink),
            ("file", b"", Link),
            ("config.lua", b"", Regular),
            ("package.xml", xml, Regular),
            ("a.xml", xml, Regular),
            ("z.xml", b"<broken", Regular),
        ] {
            let data = tar_gzip(&[("a.xml", xml, Regular), extra]);
            assert!(Package::from_bytes(&forum_archive("demo", &data)).is_err(), "{extra:?}");
        }
        let mut data = tar_gzip(&[("a.xml", xml, Regular)]);
        data.pop();
        assert!(Package::from_bytes(&forum_archive("demo", &data)).is_err());
    }

    #[test]
    fn migrated_tar_counts_outer_entries_and_bounds_padding() {
        let data = tar_gzip(&[("a.xml", b"<MudletPackage/>", tar::EntryType::Regular)]);
        let files = || BTreeMap::from([("package.xml".to_owned(), data.clone())]);
        assert!(forum_tar(&mut files(), MAX_TOTAL, 0).is_err());
        assert!(forum_tar(&mut files(), 1600, MAX_ENTRIES).is_err());
        assert!(forum_tar(&mut files(), 2048, 1).is_ok());
    }

    fn forum_archive(name: &str, data: &[u8]) -> Vec<u8> {
        let config = format!("mpackage = [[{name}]]\ndescription = [[This package was originally shared on the [Mudlet Forums] and listed on packages.mudlet.org]]");
        archive(&[("config.lua", config.as_bytes()), ("package.xml", data)])
    }

    #[test]
    fn migrated_forum_attachments_require_metadata_and_recognizable_content() {
        let lua = b"-- compass\noptions = options or {}\n";
        let package = Package::from_bytes(&forum_archive("map/compass", lua)).unwrap();
        assert_eq!(package.name, "map_compass");
        assert_eq!(package.info["mpackage"], package.name);
        assert_eq!(package.scripts[0].code.as_bytes(), lua);
        assert_eq!(package.files["package.xml"], lua);
        for name in ["a/../b", "/a", "C:/a", "a//b", "a/./b", "a/"] {
            assert!(Package::from_bytes(&forum_archive(name, lua)).is_err());
        }
        for bad in [b"not xml".as_slice(), b"local a = 1\0", b"<bad>", b"7z\xbc\xaf\x27\x1c"] {
            assert!(Package::from_bytes(&forum_archive("demo", bad)).is_err());
        }
        let plain = archive(&[("config.lua", b"mpackage = [[demo]]"), ("package.xml", lua)]);
        assert!(Package::from_bytes(&plain).is_err());
        assert!(Package::from_xml("demo", lua).is_err());
    }

    #[test]
    fn forum_import_recovers_one_missing_sibling_script_close() {
        let xml = r#"<MudletPackage><ScriptPackage>
          <Script isActive="yes"><name>one</name><script>init()</script>
          <Script isActive="yes"><name>two</name><script>run()</script></Script>
        </ScriptPackage></MudletPackage>"#;
        let package = Package::from_bytes(&forum_archive("demo", xml.as_bytes())).unwrap();
        assert_eq!(package.scripts.len(), 2);
        assert_eq!(package.scripts[1].code, "run()");
        assert!(Package::from_xml("demo", xml.as_bytes()).is_err());
        for invalid in [xml.replace("</Script>", ""), xml.replace("</name>", "</other>")] {
            assert!(Package::from_bytes(&forum_archive("demo", invalid.as_bytes())).is_err());
        }
    }

    #[test]
    fn button_layout_is_read_within_mudlets_limits() {
        let read = |fields: &str| {
            let xml = format!(
                "<MudletPackage><ActionPackage><ActionGroup><name>Bar</name>{fields}</ActionGroup></ActionPackage></MudletPackage>"
            );
            let b = definitions(&xml).unwrap().buttons.remove(0);
            (b.columns, b.offset, b.rotation)
        };
        let fields = |c: &str, o: &str, r: &str| {
            format!("<buttonColumn>{c}</buttonColumn><buttonFillerOffset>{o}</buttonFillerOffset><buttonRotation>{r}</buttonRotation>")
        };
        assert_eq!(read(""), (0, 0, 0));
        assert_eq!(read(&fields("4", "3", "2")), (4, 3, 2));
        assert_eq!(read(&fields("400", "400", "9")), (99, 98, 2));
        assert_eq!(read(&fields("-1", "2", "x")), (0, 0, 0));
    }

    #[test]
    fn nested_menus_share_action_limits() {
        let menu = |levels: usize, leaves: usize| {
            let groups = "<ActionGroup><name>Menu</name>".repeat(levels);
            let actions = "<Action><name>Look</name></Action>".repeat(leaves);
            let close = "</ActionGroup>".repeat(levels);
            definitions(&format!(
                "<MudletPackage><ActionPackage>{groups}{actions}{close}</ActionPackage></MudletPackage>"
            ))
        };
        let tree = menu(64, 448).unwrap();
        assert_eq!(tree.buttons.len(), 512);
        assert!(tree.buttons[63].group);
        assert!(!tree.buttons[64].group);
        assert_eq!(tree.buttons[511].parent, Some(63));
        assert!(menu(65, 1).is_err());
        assert!(menu(64, 449).is_err());
    }

    #[test]
    fn validates_xml_before_returning_package() {
        for xml in ["<other/>", "<MudletPackage>", "<!DOCTYPE x><MudletPackage/>"] {
            assert!(Package::from_bytes(&archive(&[("demo.xml", xml.as_bytes())])).is_err());
        }
        let bytes = archive(&[("demo.xml", b"<MudletPackage/>")]);
        assert_eq!(Package::from_bytes(&bytes).unwrap().name, "demo");
    }

    #[test]
    fn data_bundle_with_empty_sections_exposes_resources_only() {
        let data = archive(&[
            ("config.lua", b"mpackage = [[DemoArt]]\nversion = [[1]]"),
            (
                "DemoArt.xml",
                br#"<MudletPackage version="1.001"><TriggerPackage/><TimerPackage/>
            <AliasPackage/><ActionPackage/><ScriptPackage/><KeyPackage/></MudletPackage>"#,
            ),
            ("MANIFEST.json", b"{}"),
            ("assets/icons/logo.svg", b"<svg/>"),
        ]);
        let bundle = Package::from_bytes(&data).unwrap();
        assert_eq!(bundle.name, "DemoArt");
        assert!(bundle.scripts.is_empty() && bundle.aliases.is_empty());
        assert_eq!(bundle.files["assets/icons/logo.svg"], b"<svg/>");
    }

    #[test]
    #[ignore = "set TSUNAMI_PACKAGE_DIR to a local directory containing TsunamiUI.mpackage and assets/"]
    fn tsunami_artwork_and_map_bundles() {
        let dir = std::path::PathBuf::from(std::env::var_os("TSUNAMI_PACKAGE_DIR").unwrap());
        let ui = Package::open(dir.join("TsunamiUI.mpackage")).unwrap();
        let manifest: serde_json::Value = serde_json::from_slice(&ui.files["asset-manifest.json"]).unwrap();
        let artwork = manifest["artwork"].as_array().unwrap();
        assert!(!artwork.is_empty());
        for entry in artwork.iter().chain([&manifest["map"]]) {
            let name = entry["name"].as_str().unwrap();
            assert!(valid_component(name));
            let path = dir.join("assets").join(format!("{name}.mpackage"));
            assert_eq!(
                path.metadata().unwrap().len(),
                entry["bytes"].as_u64().unwrap(),
                "{name}"
            );
            let bundle = Package::open(path).unwrap_or_else(|e| panic!("{name}: {e}"));
            assert_eq!(bundle.name, name);
            assert!(bundle.scripts.is_empty() && bundle.aliases.is_empty(), "{name}");
            for (file, bytes) in entry["files"].as_object().unwrap() {
                assert_eq!(
                    bundle.files[file].len() as u64,
                    bytes.as_u64().unwrap(),
                    "{name}/{file}"
                );
            }
        }
    }

    #[test]
    #[ignore = "set TSUNAMI_UI_PACKAGE to a local TsunamiUI.mpackage"]
    fn tsunami_ui_and_nested_mapper() {
        let ui = Package::open(std::env::var_os("TSUNAMI_UI_PACKAGE").unwrap()).unwrap();
        assert_eq!(ui.name, "TsunamiUI");
        assert_eq!(ui.scripts[0].name, "TsunamiUIBootstrap");
        assert_eq!(ui.scripts[0].events, ["sysLoadEvent", "sysInstallPackage"]);
        assert!(!ui.aliases.is_empty());
        let mapper = Package::from_bytes(&ui.files["TsunamiMapper.mpackage"]).unwrap();
        assert_eq!(mapper.name, "TsunamiMapper");
        assert_eq!(mapper.scripts[0].name, "TsunamiMapperBootstrap");
        assert!(mapper.scripts[0].events.iter().any(|s| s == "sysUninstallPackage"));
        assert!(!mapper.aliases.is_empty());
    }
}
