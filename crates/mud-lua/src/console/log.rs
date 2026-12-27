//! Profile-scoped text and HTML logs. Record committed game rows independently
//! of transport fragmentation and screen wrapping.
use super::*;
use jiff::{tz::TimeZone, Timestamp};
use std::{
    fs::{File, OpenOptions},
    io::{self, Write},
    path::PathBuf,
};
use time::OffsetDateTime;

/// Optional UTC filename prefix. The extension and unique session ID stay host-controlled.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Deserialize, serde::Serialize)]
#[serde(try_from = "String", into = "String")]
pub struct LogTemplate([u8; 48]);

impl Default for LogTemplate {
    fn default() -> Self {
        Self([0; 48])
    }
}

impl TryFrom<String> for LogTemplate {
    type Error = &'static str;

    fn try_from(value: String) -> Result<Self, Self::Error> {
        let mut template = Self::default();
        let mut bytes = value.bytes();
        while let Some(b) = bytes.next() {
            if b == b'%' {
                if !bytes.next().is_some_and(|token| b"YmdHMS".contains(&token)) {
                    return Err("unknown transcript date field");
                }
            } else if !b"_-".contains(&b) && !b.is_ascii_alphanumeric() {
                return Err("invalid transcript filename character");
            }
        }
        if value.len() > template.0.len() {
            return Err("transcript template too long");
        }
        template.0[..value.len()].copy_from_slice(value.as_bytes());
        Ok(template)
    }
}

impl From<LogTemplate> for String {
    fn from(value: LogTemplate) -> Self {
        value.0.into_iter().take_while(|b| *b != 0).map(char::from).collect()
    }
}

impl LogTemplate {
    fn stem(self, now: OffsetDateTime) -> String {
        let template = String::from(self);
        let id = now.unix_timestamp_nanos();
        if template.is_empty() {
            return format!("session-{id}");
        }
        let label = template
            .replace("%Y", &format!("{:04}", now.year()))
            .replace("%m", &format!("{:02}", now.month() as u8))
            .replace("%d", &format!("{:02}", now.day()))
            .replace("%H", &format!("{:02}", now.hour()))
            .replace("%M", &format!("{:02}", now.minute()))
            .replace("%S", &format!("{:02}", now.second()));
        format!("session-{label}--{id}")
    }
}

struct PendingLine {
    // Keep the original destination even when a callback switches logs.
    file: Rc<File>,
    marker: u64,
    prompt: bool,
    input: Option<PendingInput>,
    tail: String,
}

enum PendingInput {
    Text(String),
    Html(HtmlRow),
}

struct HtmlRow {
    original: mud_core::buffer::Line,
    background: Color,
    stamp: Option<String>,
    prompt: bool,
}

impl HtmlRow {
    fn render(&self, current: Option<&mud_core::buffer::Line>) -> String {
        // Recoloring in a trigger is visible in the log. Keep original text
        // across wrapping and edits, and never undo the game's concealment.
        let row = current
            .filter(|row| {
                row.trigger_row == self.original.trigger_row
                    && row.text == self.original.text
                    && !self.original.format.iter().any(|c| c.flags.contains(Attr::CONCEALED))
            })
            .unwrap_or(&self.original);
        render_html(row, self.background, self.stamp.as_deref(), self.prompt)
    }
}

fn render_html(row: &mud_core::buffer::Line, bg: Color, stamp: Option<&str>, prompt: bool) -> String {
    let mut html = row.log_html(bg, stamp);
    if !prompt {
        html.push_str("<br>");
    }
    html
}

#[derive(Default)]
pub struct Log {
    pub template: LogTemplate,
    pub(crate) profile: String,
    pub(crate) font: String,
    pub(crate) home: Option<PathBuf>,
    pub(crate) config: std::rc::Weak<RefCell<crate::config::Config>>,
    output: Option<(Rc<File>, String)>,
    // A trigger can echo or feed more lines before another rule suppresses
    // the original. Keep the formatted input separate from that later text.
    pending: Vec<PendingLine>,
    prompt_open: bool,
    behind_prompt: String,
    html: bool,
    timestamps: bool,
    background: Option<Color>,
    failure: Option<io::Error>,
    revision: u64,
    open_error: Option<String>,
}

impl Drop for Log {
    fn drop(&mut self) {
        self.end();
    }
}

impl Log {
    // UI and Lua share the actual writer. Changes from either invalidate
    // outstanding requests, including a stop followed by a new log.
    pub fn snapshot(&self) -> serde_json::Value {
        serde_json::json!({
            "revision": self.revision,
            "active": self.active(),
            "path": self.output.as_ref().map(|(_,path)| path),
            "html": self.html,
            "timestamps": self.timestamps,
            "error": self.failure.as_ref().map(ToString::to_string).or_else(|| self.open_error.clone())
        })
    }

    pub fn request(&mut self, revision: u64, start: bool, html: bool, timestamps: bool, background: Color) {
        if self.revision != revision || self.active() == start {
            return;
        }
        self.failure = None;
        if start {
            let _ = self.begin(html, timestamps, background);
        } else {
            self.end();
        }
    }

    fn end(&mut self) {
        self.finish_prompt();
        if let Some((file, _)) = self.output.take().filter(|_| self.html) {
            self.deliver(&file, "</div></body></html>\n");
        }
        self.revision += 1;
    }

    fn begin(&mut self, html: bool, timestamps: bool, background: Color) -> io::Result<String> {
        self.revision += 1;
        self.prompt_open = false;
        self.behind_prompt.clear();
        self.html = html;
        self.timestamps = timestamps;
        self.background = Some(background);
        self.open_error = None;
        let (file, path) = self.open().inspect_err(|e| self.open_error = Some(e.to_string()))?;
        self.output = Some((Rc::new(file), path.clone()));
        Ok(path)
    }

    fn open(&self) -> io::Result<(File, String)> {
        let extension = if self.html { "html" } else { "txt" };
        let dir = self
            .home
            .as_ref()
            .ok_or_else(|| io::Error::other("no profile directory"))?
            .join("logs");
        std::fs::create_dir_all(&dir)?;
        let mut options = OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let stem = self.template.stem(OffsetDateTime::now_utc());
        for suffix in 0..100 {
            let path = dir.join(format!("{stem}-{suffix}.{extension}"));
            match options.open(&path) {
                Ok(mut file) => {
                    if self.html {
                        let background = self.background.unwrap_or(Color::BLACK).hex_rgb();
                        let mut title = String::new();
                        mud_core::html::push_escaped(&mut title, &self.profile);
                        let font = if !self.font.is_empty()
                            && self.font.chars().all(|c| c.is_alphanumeric() || " -_.".contains(c))
                        {
                            &self.font
                        } else {
                            "monospace"
                        };
                        write!(
                            file,
                            r#"<!doctype html><html><head><meta charset="utf-8"><meta http-equiv="Content-Security-Policy" content="default-src 'none'; style-src 'unsafe-inline'"><title>MUD session — {title}</title><style>body{{background:{background};color:#ddd;font-size:16px;font-family: '{font}', monospace;white-space:pre-wrap;overflow-wrap:anywhere}}</style></head><body><div>"#
                        )?;
                    }
                    return Ok((file, mud_core::script_path(&path)));
                }
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
                Err(e) => return Err(e),
            }
        }
        Err(io::Error::other("no available log file name"))
    }

    pub fn active(&self) -> bool {
        self.output.is_some()
    }

    pub fn append(&mut self, text: &str) {
        if !self.active() {
            return;
        }
        if self.html {
            let mut escaped = String::new();
            mud_core::html::push_escaped(&mut escaped, text);
            self.write(&escaped);
        } else {
            self.write(text);
        }
    }

    // TBuffer.cpp:7239-7277. A deleted line leaves the preceding
    // prompt open for its command. Keep only explicit appendLog text
    // behind it and bound the amount held during a run of gagged lines.
    fn explicit_append(&mut self, text: &str) {
        if self.prompt_open
            && self.pending.last().is_some_and(|line| {
                line.input.is_none()
                    && self
                        .output
                        .as_ref()
                        .is_some_and(|(file, _)| Rc::ptr_eq(file, &line.file))
            })
        {
            if self.behind_prompt.len().saturating_add(text.len()) <= 1024 * 1024 {
                self.behind_prompt.push_str(text);
                return;
            }
            self.finish_prompt();
        }
        self.append(text);
    }

    fn finish_prompt(&mut self) {
        self.prompt_open = false;
        let deferred = std::mem::take(&mut self.behind_prompt);
        if !deferred.is_empty() {
            self.append(&deferred);
        }
    }

    /// Called only for a visible command after the remote echo guard.
    pub(super) fn command(&mut self, text: &str) {
        if !self.active() {
            return;
        }
        self.append(text);
        self.write(if self.html { "<br>" } else { "\n" });
        self.finish_prompt();
    }

    pub fn stage_line(&mut self, line: &mud_core::buffer::Line, prompt: bool) {
        let Some((file, _)) = &self.output else { return };
        self.pending.push(PendingLine {
            file: file.clone(),
            marker: line.trigger_row,
            prompt,
            input: Some(if self.html {
                PendingInput::Html(HtmlRow {
                    original: line.clone(),
                    background: self.background.unwrap_or(Color::BLACK),
                    stamp: self.timestamps.then(|| utc_timestamp(line.time)).flatten(),
                    prompt,
                })
            } else {
                PendingInput::Text(self.format_text(line, prompt))
            }),
            tail: String::new(),
        });
    }

    // A nested callback may delete the outer row. Match the row identity,
    // never the cursor index, and preserve explicit appends and nested lines.
    pub(super) fn deleted(&mut self, marker: u64) {
        if let Some(line) = self.pending.iter_mut().rev().find(|p| p.marker == marker) {
            line.input = None;
        }
    }

    /// `joined`: trigger output continued the input line (see `LineOutput`),
    /// so the line's ending moves behind the first line of that output.
    pub fn finish_line(&mut self, omit: bool, current: Option<&mud_core::buffer::Line>, joined: Option<bool>) {
        if let Some(mut line) = self.pending.pop() {
            let end = if self.html { "<br>" } else { "\n" };
            let input = line.input.filter(|_| !omit).map(|input| match input {
                PendingInput::Text(text) => text,
                PendingInput::Html(html) => html.render(current),
            });
            if joined == Some(true) && (input.is_some() || !line.tail.is_empty()) && !line.tail.ends_with(end) {
                line.tail.push_str(end);
            }
            if let Some(text) = input {
                if self.pending.is_empty()
                    && self
                        .output
                        .as_ref()
                        .is_some_and(|(file, _)| Rc::ptr_eq(file, &line.file))
                {
                    self.finish_prompt();
                    self.prompt_open = line.prompt;
                }
                // The output that ends the line may sit in another log file.
                let text = match joined {
                    Some(opened) if opened || line.tail.contains('\n') => text.strip_suffix(end).unwrap_or(&text),
                    _ => &text,
                };
                self.deliver(&line.file, text);
            }
            if !line.tail.is_empty() {
                self.deliver(&line.file, &line.tail);
            }
        }
    }

    fn write(&mut self, text: &str) {
        if let Some((file, _)) = &self.output {
            self.deliver(&file.clone(), text);
        }
    }

    fn deliver(&mut self, destination: &Rc<File>, text: &str) {
        if let Some(line) = self
            .pending
            .last_mut()
            .filter(|line| Rc::ptr_eq(&line.file, destination))
        {
            line.tail.push_str(text);
            return;
        }
        let mut file = destination.as_ref();
        let clean: String = text
            .chars()
            .filter(|c| !c.is_control() || matches!(c, '\n' | '\t'))
            .collect();
        if let Err(err) = file.write_all(clean.as_bytes()) {
            if self
                .output
                .as_ref()
                .is_some_and(|(current, _)| Rc::ptr_eq(current, destination))
            {
                self.output = None;
                self.revision += 1;
            }
            self.failure = Some(err);
        }
    }

    pub fn committed(&mut self, line: &mud_core::buffer::Line, prompt: bool) {
        if !self.active() {
            return;
        }
        self.finish_prompt();
        self.prompt_open = prompt;
        let text = if self.html {
            let stamp = self.timestamps.then(|| utc_timestamp(line.time)).flatten();
            render_html(line, self.background.unwrap_or(Color::BLACK), stamp.as_deref(), prompt)
        } else {
            self.format_text(line, prompt)
        };
        self.write(&text);
    }

    fn format_text(&self, line: &mud_core::buffer::Line, prompt: bool) -> String {
        let stamp = self.timestamps.then(|| utc_timestamp(line.time)).flatten();
        let units: Vec<u16> = line
            .text
            .iter()
            .enumerate()
            .map(|(i, &unit)| {
                if line
                    .format
                    .get(i)
                    .is_some_and(|cell| !cell.flags.intersects(Attr::CONCEALED))
                {
                    unit
                } else {
                    32
                }
            })
            .collect();
        let mut text = stamp.unwrap_or_default();
        text.push_str(&String::from_utf16_lossy(&units));
        if !prompt {
            text.push('\n');
        }
        text
    }
}

pub(super) fn start(lua: &Lua, w: &mut Windows, a: &Args) -> Ret {
    let enabled = a.boolean(1, "turn logging on/off")?;
    let log = &mut w.log;
    if let Some(e) = log.failure.take() {
        return warn(lua, format!("Main console output could not be logged to file: {e}"));
    }
    if let Some((_, path)) = &log.output {
        if enabled {
            return ret(
                lua,
                (
                    Value::Nil,
                    format!("Main console output is already being logged to file: {path}"),
                    path.as_str(),
                    -1,
                ),
            );
        }
        let path = path.clone();
        log.end();
        return ret(
            lua,
            (
                true,
                format!("Main console output has stopped being logged to file: {path}"),
                path,
                0,
            ),
        );
    }
    if !enabled {
        return ret(
            lua,
            (
                Value::Nil,
                "Main console output was already not being logged to a file.",
                Value::Nil,
                -2,
            ),
        );
    }
    let (html, timestamps) = log
        .config
        .upgrade()
        .map(|config| {
            let config = config.borrow();
            (
                config.switch("logInHTML") == Some(true),
                config.switch("logTimestamps") == Some(true),
            )
        })
        .unwrap_or_default();
    log.font.clone_from(&w.main.font_family);
    match log.begin(html, timestamps, w.main.buffer.palette.bg) {
        Ok(path) => ret(
            lua,
            (
                true,
                format!("Main console output has started to be logged to file: {path}"),
                path,
                1,
            ),
        ),
        Err(e) => warn(lua, format!("Main console output could not be logged to file: {e}")),
    }
}

pub(super) fn append(_: &Lua, w: &mut Windows, a: &Args) -> Ret {
    w.log
        .explicit_append(&a.string_optional(1, "text to append to logfile")?);
    nothing()
}

pub(super) fn stamp(lua: &Lua, w: &mut Windows, a: &Args) -> Ret {
    let (name, i) = leading_window_name(a, 1)?;
    let y = a.int(i, "line number")?;
    if y < 0 {
        return warn(lua, format!("line number {y} invalid, it should not be negative"));
    }
    let Some(c) = w.console(&name) else {
        return warn(lua, format!("mini console, user window or buffer '{name}' not found"));
    };
    let Some(line) = c.buffer.lines.get(y as usize) else {
        return warn(
            lua,
            format!("line number {y} invalid, it is beyond the last line of the buffer"),
        );
    };
    match timestamp(line.time) {
        Some(text) => ret(lua, text),
        None => warn(lua, "timestamp out of range"),
    }
}

/// The system's time zone, as Mudlet's `QDateTime::currentDateTime()` uses it. Jiff caches the lookup.
fn local_zone() -> TimeZone {
    TimeZone::try_system().unwrap_or(TimeZone::UTC)
}

/// The local time of day a line arrived, for both Lua and the screen.
pub fn timestamp(time: i64) -> Option<String> {
    stamp_in(time, local_zone)
}

/// Saved logs are often shared, so their stamps and file names stay in UTC.
fn utc_timestamp(time: i64) -> Option<String> {
    stamp_in(time, || TimeZone::UTC)
}

fn stamp_in(time: i64, zone: impl FnOnce() -> TimeZone) -> Option<String> {
    match time {
        mud_core::buffer::NO_TIMESTAMP => Some(String::new()),
        mud_core::buffer::WRAPPED_TIMESTAMP => Some("------------ ".into()),
        millis => {
            let t = Timestamp::from_millisecond(millis).ok()?.to_zoned_datetime(zone());
            Some(format!(
                "{:02}:{:02}:{:02}.{:03} ",
                t.hour(),
                t.minute(),
                t.second(),
                t.millisecond()
            ))
        }
    }
}

pub(super) fn now(lua: &Lua, _: &mut Windows, a: &Args) -> Ret {
    let string = !a.is_empty() && a.boolean_optional(1, "return as string")?;
    let fmt = if a.len() > 1 {
        a.string(2, "custom time format")?
    } else {
        "yyyy.MM.dd hh:mm:ss.zzz".to_string()
    };
    let t = Timestamp::now().to_zoned_datetime(local_zone());
    if !string {
        let table = lua.create_table()?;
        table.set("year", t.year())?;
        table.set("month", t.month())?;
        table.set("day", t.day())?;
        table.set("hour", t.hour())?;
        table.set("min", t.minute())?;
        table.set("sec", t.second())?;
        table.set("msec", t.millisecond())?;
        return ret(lua, table);
    }
    let mut out = String::new();
    let mut rest = fmt.as_str();
    let mut quoted = false;
    while let Some(ch) = rest.chars().next() {
        if ch == '\'' {
            if rest.starts_with("''") {
                out.push(ch);
                rest = &rest[2..];
            } else {
                quoted = !quoted;
                rest = &rest[1..];
            }
            continue;
        }
        if !quoted {
            let num = match ch {
                'y' => Some(i32::from(t.year())),
                'M' => Some(i32::from(t.month())),
                'd' => Some(i32::from(t.day())),
                'H' | 'h' => Some(i32::from(t.hour())),
                'm' => Some(i32::from(t.minute())),
                's' => Some(i32::from(t.second())),
                'z' => Some(i32::from(t.millisecond())),
                _ => None,
            };
            if let Some(value) = num {
                let max = match ch {
                    'y' => 4,
                    'z' => 3,
                    _ => 2,
                };
                let width = rest.chars().take(max).take_while(|&next| next == ch).count();
                let value = if ch == 'y' && width == 2 { value % 100 } else { value };
                out.push_str(&format!("{value:0width$}"));
                rest = &rest[width..];
                continue;
            }
        }
        out.push(ch);
        rest = &rest[ch.len_utf8()..];
    }
    ret(lua, out)
}

#[cfg(test)]
mod template_tests {
    use super::*;

    #[test]
    fn transcript_template_stays_in_one_filename_and_uses_utc() {
        let now = OffsetDateTime::UNIX_EPOCH;
        assert_eq!(LogTemplate::default().stem(now), "session-0");
        let template = LogTemplate::try_from("hunt_%Y%m%d-%H%M%S".to_owned()).unwrap();
        assert_eq!(template.stem(now), "session-hunt_19700101-000000--0");
        for bad in ["..", "/etc", "x:y", "a\\b", "x\n", "%", "%Z", "%n", &"x".repeat(49)] {
            assert!(LogTemplate::try_from(bad.to_owned()).is_err());
        }
    }
}
