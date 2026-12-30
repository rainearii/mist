//! TLuaInterpreterUI geometry queries and Host::checkMainWindowClasses.
use super::*;
use std::io::Read;

#[derive(Clone, Copy, PartialEq, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Device {
    pub coarse: bool,
    pub hover: bool,
    pub ratio: f64,
    /// Width of a character of the default console font at 1, 2, … points, in
    /// pixels. Zero when the page did not say.
    #[serde(default)]
    pub advance: [f32; 24],
}

impl Device {
    /// Each width must be possible for its size, or wrapping would go wrong.
    pub fn valid(&self) -> bool {
        let sizes = (1_u8..).map(|points| f32::from(points) * 96.0 / 72.0);
        (0.05..=64.0).contains(&self.ratio)
            && self
                .advance
                .iter()
                .zip(sizes)
                .all(|(&width, em)| width == 0.0 || (0.25 * em..=2.0 * em + 1.0).contains(&width))
    }
}

impl Default for Device {
    fn default() -> Self {
        Self {
            coarse: false,
            hover: true,
            ratio: 1.0,
            advance: [0.0; 24],
        }
    }
}

fn classes((width, height): (i32, i32)) -> [&'static str; 3] {
    [
        match width {
            ..600 => "compact",
            600..840 => "medium",
            _ => "expanded",
        },
        match height {
            ..480 => "compact",
            480..900 => "medium",
            _ => "expanded",
        },
        if height >= width { "portrait" } else { "landscape" },
    ]
}

impl Windows {
    /// Returns whether the host should emit sysMainWindowClassChanged after resize.
    pub fn update_viewport(&mut self, size: (i32, i32), device: Device) -> bool {
        // Scripts ask for a character's width when they need it, so a new one is no event.
        let before = Device {
            advance: device.advance,
            ..self.device
        };
        let changed = self.main_window_size.map(classes) != Some(classes(size)) || device != before;
        self.main_window_size = Some(size);
        self.layout_frames();
        self.device = device;
        changed
    }

    pub fn device(&self) -> &Device {
        &self.device
    }

    /// The width of a character in a console, as the page measured it.
    pub(super) fn measured_advance(&self, name: &str) -> Option<f64> {
        let console = self.console(name).filter(|_| !is_main(name))?;
        let at = usize::try_from(console.font_size).ok()?.checked_sub(1)?;
        let width = f64::from(*self.device.advance.get(at)?);
        (width > 0.0 && console.font_family == mud_core::console::DEFAULT_FONT).then_some(width)
    }

    pub fn adaptive_layout(&self) -> bool {
        !self.adaptive_owners.is_empty()
    }
}

pub(super) fn info(lua: &Lua, w: &mut Windows, _: &Args) -> Ret {
    let Some((width, height)) = w.main_window_size else {
        return warn(lua, "the profile has no main window");
    };
    let [wc, hc, orientation] = classes((width, height));
    let t = lua.create_table()?;
    t.set("width", width)?;
    t.set("height", height)?;
    t.set("widthClass", wc)?;
    t.set("heightClass", hc)?;
    t.set("orientation", orientation)?;
    t.set("pointer", if w.device.coarse { "coarse" } else { "fine" })?;
    t.set("hover", w.device.hover)?;
    t.set("devicePixelRatio", w.device.ratio)?;
    t.set("pixelScale", 1)?;
    ret(lua, t)
}

pub(super) fn adaptive(lua: &Lua, w: &mut Windows, a: &Args) -> Ret {
    let owner = a.string(1, "owner")?;
    if owner.is_empty() {
        return warn(lua, "owner must not be an empty string");
    }
    if a.boolean(2, "adaptive")? {
        w.adaptive_owners.insert(owner);
    } else {
        w.adaptive_owners.remove(&owner);
    }
    ret(lua, true)
}

pub(super) fn geometry(lua: &Lua, w: &mut Windows, a: &Args) -> Ret {
    let name = a.string(1, "window name")?;
    if is_main(&name) {
        let (width, height) = w.main_window_size.unwrap_or((-1, -1));
        return ret(lua, (0, 0, width, height));
    }
    let Some(item) = w.widgets.items.get(&name) else {
        return not_found(lua, &name);
    };
    ret(lua, (item.position.0, item.position.1, item.size.0, item.size.1))
}

// Probe local metadata only. Never resolve external references in an SVG.
pub(super) fn image_size(lua: &Lua, path: &str) -> Option<(usize, usize)> {
    const LIMIT: u64 = 16 * 1024 * 1024;
    let packaged = match mounted_resource(lua, path) {
        Some(Value::Function(read)) => read.call::<Option<mlua::LuaString>>(()).ok()?,
        Some(Value::String(bytes)) => Some(bytes),
        _ => None,
    };
    if let Some(bytes) = packaged {
        let bytes = bytes.as_bytes();
        return (bytes.len() as u64 <= LIMIT).then(|| blob_size(&bytes)).flatten();
    }
    let meta = std::fs::metadata(path).ok()?;
    if !meta.is_file() || meta.len() > LIMIT {
        return None;
    }
    let mut data = Vec::new();
    std::fs::File::open(path)
        .ok()?
        .take(LIMIT + 1)
        .read_to_end(&mut data)
        .ok()?;
    if data.len() as u64 > LIMIT {
        return None;
    }
    blob_size(&data)
}

fn blob_size(data: &[u8]) -> Option<(usize, usize)> {
    if let Ok(size) = imagesize::blob_size(data) {
        return (size.width > 0 && size.height > 0).then_some((size.width, size.height));
    }
    let options = roxmltree::ParsingOptions {
        nodes_limit: 100_000,
        ..Default::default()
    };
    let text = std::str::from_utf8(data).ok()?;
    if !mud_core::xml_cost::affordable(text) {
        return None;
    }
    let doc = roxmltree::Document::parse_with_options(text, options).ok()?;
    let svg = doc.root_element();
    if svg.tag_name().name() != "svg" {
        return None;
    }
    let dim = |s: &str| {
        let s = s.trim();
        let n = s.strip_suffix("px").unwrap_or(s).parse::<f64>().ok()?;
        (n > 0.0 && n <= i32::MAX as f64).then_some(n.ceil() as usize)
    };
    if let (Some(w), Some(h)) = (
        svg.attribute("width").and_then(dim),
        svg.attribute("height").and_then(dim),
    ) {
        return Some((w, h));
    }
    let mut values = svg
        .attribute("viewBox")?
        .split(|c: char| c == ',' || c.is_whitespace())
        .filter(|s| !s.is_empty());
    values.next()?.parse::<f64>().ok()?;
    values.next()?.parse::<f64>().ok()?;
    let size = (dim(values.next()?)?, dim(values.next()?)?);
    values.next().is_none().then_some(size)
}

pub(super) fn image(lua: &Lua, _: &mut Windows, a: &Args) -> Ret {
    let path = a.string(1, "image location")?;
    if path.is_empty() {
        return warn(lua, "image location cannot be an empty string");
    }
    match image_size(lua, &path) {
        Some(pair) => ret(lua, pair),
        None => warn(
            lua,
            format!("couldn't retrieve image size, is the location '{path}' correct?"),
        ),
    }
}

// The size an inline style in a label's own HTML gives.
fn points(style: &str) -> Option<i32> {
    let value = style.split_once("font-size:")?.1.trim_start();
    let n = value.find(|c: char| !c.is_ascii_digit() && c != '.')?;
    let size = value[..n].parse::<f64>().ok()?;
    let pt = if value[n..].starts_with("px") {
        size * 0.75
    } else if value[n..].starts_with("pt") {
        size
    } else {
        return None;
    };
    Some((pt.round() as i32).clamp(1, 1000))
}

// Synchronous Lua queries must work before the first browser frame.
pub(super) fn hint(lua: &Lua, w: &mut Windows, a: &Args) -> Ret {
    let name = a.string(1, "label name")?;
    if name.is_empty() {
        return warn(lua, "label name cannot be an empty string");
    }
    let Some(item) = w.widgets.items.get(&name).filter(|item| item.kind == "label") else {
        return warn(lua, format!("label '{name}' does not exist"));
    };
    // QLabel::sizeHint is never below the sheet's minimum; an SVG drawn
    // under an empty label answers with its own size.
    let label = w.labels.get(&name);
    let least = label.map_or((0, 0), |l| l.sheet_minimum);
    let at_least = |(width, height): (i32, i32)| (width.max(least.0), height.max(least.1));
    if let Some(m) = label.and_then(|l| l.movie.as_ref()) {
        return ret(lua, at_least((m.width as i32, m.height as i32)));
    }
    let mut text = String::new();
    let mut size = label.and_then(|l| l.sheet_size);
    let mut rest = item.text.as_str();
    while let Some((prefix, tag)) = rest.split_once('<') {
        let Some((tag, tail)) = tag.split_once('>') else { break };
        text.push_str(prefix);
        size = size.or_else(|| points(tag));
        if tag.trim_end_matches([' ', '/']).eq_ignore_ascii_case("br") {
            text.push('\n');
        }
        rest = tail;
    }
    text.push_str(rest);
    let plain = text
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&nbsp;", " ")
        .replace("&quot;", "\"")
        .replace("&apos;", "'")
        .replace("&amp;", "&");
    let drawn = label
        .filter(|l| l.pixmap || plain.trim().is_empty())
        .and_then(|l| l.image.as_ref().and(l.image_size).map(|size| (l.pixmap, size)));
    if let Some((pixmap, (width, height))) = drawn {
        let size = (
            width.min(i32::MAX as usize) as i32,
            height.min(i32::MAX as usize) as i32,
        );
        return ret(lua, if pixmap { at_least(size) } else { size });
    }
    let (advance, line) = font_metrics(size.or_else(|| label.and_then(|l| l.font_size)).unwrap_or(12));
    let mut width = 0;
    let mut height = 0_i32;
    for row in plain.split('\n') {
        let columns = mud_core::wrap::display_columns(row, w.main.buffer.wide_ambiguous);
        width = width.max(advance.saturating_mul(columns.min(i32::MAX as usize) as i32));
        height = height.saturating_add(line);
    }
    ret(lua, at_least((width, height)))
}

#[cfg(test)]
mod tests {
    #[test]
    fn an_svg_that_takes_the_parser_minutes_has_no_size() {
        let svg = |names: usize, body: usize| {
            let names: String = (0..names).map(|i| format!(" xmlns:a{i}='u'")).collect();
            format!(
                "<svg xmlns='http://www.w3.org/2000/svg' width='30' height='20'{names}>{}</svg>",
                "<a xmlns='u'/>".repeat(body)
            )
        };
        assert_eq!(super::blob_size(svg(2, 2).as_bytes()), Some((30, 20)));
        assert_eq!(super::blob_size(svg(20_000, 20_000).as_bytes()), None);
    }
}
