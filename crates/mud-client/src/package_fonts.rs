//! Fonts inside packages (Mudlet Host::installPackageFonts). The page draws
//! with them under names of its own, so a package cannot change menus.
use serde::Serialize;
use std::sync::Arc;

const MAX_FONT: usize = 16 * 1024 * 1024;
const MAX_TOTAL: usize = 64 * 1024 * 1024;
const MAX_FONTS: usize = 64;

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Face {
    pub family: String,
    /// As CSS has them.
    pub weight: String,
    pub italic: bool,
    pub stretch: &'static str,
}

#[derive(Clone)]
struct Font {
    package: String,
    id: u32,
    faces: Vec<Face>,
    data: Arc<Vec<u8>>,
}

#[derive(Default)]
pub struct Fonts {
    all: Vec<Font>,
    last: u32,
}

impl Fonts {
    pub fn add(&mut self, package: &str, file: &str, data: &[u8]) {
        let font = file
            .rsplit_once('.')
            .is_some_and(|(_, ext)| ext.eq_ignore_ascii_case("ttf") || ext.eq_ignore_ascii_case("otf"));
        let total: usize = self.all.iter().map(|font| font.data.len()).sum();
        if !font || data.len() > MAX_FONT || total + data.len() > MAX_TOTAL || self.all.len() >= MAX_FONTS {
            return;
        }
        let Some(faces) = faces(data) else { return };
        self.last += 1;
        self.all.push(Font {
            package: package.into(),
            id: self.last,
            faces,
            data: Arc::new(data.to_vec()),
        });
    }

    pub fn remove(&mut self, package: &str) {
        self.all.retain(|font| font.package != package);
    }

    pub fn families(&self, package: &str) -> Vec<String> {
        let fonts = self.all.iter().filter(|font| font.package == package);
        fonts
            .flat_map(|font| font.faces.iter().map(|face| face.family.clone()))
            .collect()
    }

    pub fn list(&self) -> serde_json::Value {
        let fonts = self.all.iter();
        fonts
            .map(|font| serde_json::json!({"id":font.id,"faces":font.faces}))
            .collect()
    }

    pub fn data(&self, id: u32) -> Option<Arc<Vec<u8>>> {
        self.all.iter().find(|font| font.id == id).map(|font| font.data.clone())
    }
}

fn u16_at(data: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_be_bytes(data.get(at..at.checked_add(2)?)?.try_into().ok()?))
}

fn table<'a>(data: &'a [u8], tag: &[u8; 4]) -> Option<&'a [u8]> {
    let number = |at: usize| Some(u32::from_be_bytes(data.get(at..at + 4)?.try_into().ok()?) as usize);
    (0..usize::from(u16_at(data, 4)?)).find_map(|i| {
        let at = 12 + i * 16;
        if data.get(at..at + 4)? != tag {
            return None;
        }
        let start = number(at + 8)?;
        data.get(start..start.checked_add(number(at + 12)?)?)
    })
}

/// The English name `id`, as Windows stores it, or else the one for old Macs.
fn name(table: &[u8], id: u16) -> Option<String> {
    let strings = usize::from(u16_at(table, 4)?);
    let mut best: Option<(u8, String)> = None;
    for i in 0..usize::from(u16_at(table, 2)?) {
        let at = 6 + i * 12;
        let field = |n: usize| u16_at(table, at + n * 2);
        let (platform, encoding, language) = (field(0)?, field(1)?, field(2)?);
        if field(3)? != id {
            continue;
        }
        let start = strings + usize::from(field(5)?);
        let Some(raw) = table.get(start..start + usize::from(field(4)?)) else {
            continue;
        };
        let wide = || {
            let units: Vec<_> = raw.as_chunks().0.iter().map(|b| u16::from_be_bytes(*b)).collect();
            String::from_utf16(&units).ok()
        };
        let (rank, text) = match (platform, encoding) {
            (3, 1 | 10) if language == 0x409 => (3, wide()),
            (3, 1 | 10) | (0, _) => (2, wide()),
            (1, 0) if raw.is_ascii() => (1, String::from_utf8(raw.to_vec()).ok()),
            _ => continue,
        };
        let Some(text) = text.map(|text| text.trim().to_owned()) else {
            continue;
        };
        let fits =
            !text.is_empty() && text.len() <= 96 && !text.contains(|c: char| c.is_control() || "\"'\\".contains(c));
        if fits && best.as_ref().is_none_or(|(old, _)| rank > *old) {
            best = Some((rank, text));
        }
    }
    best.map(|(_, text)| text)
}

/// A font has the family name that old programs use, such as "Inconsolata
/// Condensed", and can have another that joins all its widths and weights.
fn faces(data: &[u8]) -> Option<Vec<Face>> {
    if !matches!(data.get(..4)?, [0, 1, 0, 0] | b"OTTO" | b"true") {
        return None;
    }
    let names = table(data, b"name")?;
    let os2 = table(data, b"OS/2").unwrap_or_default();
    let weight = u16_at(os2, 4).filter(|w| (1..=1000).contains(w)).unwrap_or(400);
    let style = u16_at(os2, 62).unwrap_or(0);
    let width = u16_at(os2, 6).unwrap_or(5);
    let variable = table(data, b"fvar").is_some();
    let face = |family, weight: u16, stretch| Face {
        family,
        weight: if variable { "1 1000".into() } else { weight.to_string() },
        italic: style & 1 != 0,
        stretch,
    };
    let whole = name(names, 16);
    let old = name(names, 1);
    let mut out = Vec::new();
    if let Some(old) = old.filter(|old| whole.as_ref() != Some(old)) {
        // This family has a regular and a bold, whatever their weight within the whole.
        let weight = match (&whole, style & 32 != 0) {
            (None, _) => weight,
            (_, true) => 700,
            _ => 400,
        };
        out.push(face(old, weight, "100%"));
    }
    if let Some(whole) = whole {
        let stretch = match width {
            1 => "50%",
            2 => "62.5%",
            3 => "75%",
            4 => "87.5%",
            6 => "112.5%",
            7 => "125%",
            8 => "150%",
            9 => "200%",
            _ => "100%",
        };
        out.push(face(whole, weight, stretch));
    }
    (!out.is_empty()).then_some(out)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// A font without letters: only its names, weight, style and width.
    pub(crate) fn font(names: &[(u16, &str)], weight: u16, style: u16, width: u16) -> Vec<u8> {
        let (mut records, mut strings) = (Vec::new(), Vec::new());
        for (id, text) in names {
            let raw: Vec<u8> = text.encode_utf16().flat_map(u16::to_be_bytes).collect();
            for n in [3, 1, 0x409, *id, raw.len() as u16, strings.len() as u16] {
                records.extend(n.to_be_bytes());
            }
            strings.extend(raw);
        }
        let mut name: Vec<u8> = [0, names.len() as u16, 6 + records.len() as u16]
            .into_iter()
            .flat_map(u16::to_be_bytes)
            .collect();
        name.extend(records);
        name.extend(strings);
        let mut os2 = vec![0; 78];
        os2[4..6].copy_from_slice(&weight.to_be_bytes());
        os2[6..8].copy_from_slice(&width.to_be_bytes());
        os2[62..64].copy_from_slice(&style.to_be_bytes());
        let mut out = vec![0, 1, 0, 0, 0, 2, 0, 0, 0, 0, 0, 0];
        let mut at = 12 + 32;
        for (tag, data) in [(b"OS/2", &os2), (b"name", &name)] {
            out.extend(tag);
            out.extend([0; 4]);
            out.extend((at as u32).to_be_bytes());
            out.extend((data.len() as u32).to_be_bytes());
            at += data.len();
        }
        out.extend(os2);
        out.extend(name);
        out
    }

    #[test]
    fn families_weights_and_widths_come_from_the_file() {
        let of = |names: &[(u16, &str)], weight, style, width| {
            let faces = faces(&font(names, weight, style, width)).unwrap();
            faces
                .into_iter()
                .map(|f| format!("{} {} {} {}", f.family, f.weight, f.italic, f.stretch))
                .collect::<Vec<_>>()
        };
        assert_eq!(of(&[(1, "Glitch")], 400, 64, 5), ["Glitch 400 false 100%"]);
        assert_eq!(of(&[(1, "Glitch")], 700, 33, 5), ["Glitch 700 true 100%"]);
        assert_eq!(
            of(&[(1, "Mono Condensed SemiBold"), (16, "Mono")], 600, 64, 3),
            ["Mono Condensed SemiBold 400 false 100%", "Mono 600 false 75%"]
        );
        for bad in ["", "a\"b", "a\\b", "a\nb", &"x".repeat(97)] {
            assert_eq!(faces(&font(&[(1, bad)], 400, 64, 5)), None, "{bad:?}");
        }
    }

    #[test]
    fn a_damaged_font_is_left_out() {
        let good = font(&[(1, "Glitch"), (16, "Gl")], 400, 64, 5);
        for end in 0..good.len() {
            let _ = faces(&good[..end]);
        }
        for at in 0..good.len() {
            let mut bad = good.clone();
            bad[at] = 255;
            let _ = faces(&bad);
        }
        let mut fonts = Fonts::default();
        fonts.add("Look", "a.ttf", b"not a font");
        fonts.add("Look", "a.txt", &good);
        assert!(fonts.families("Look").is_empty());
        fonts.add("Look", "sub/A.TTF", &good);
        assert_eq!(fonts.families("Look"), ["Glitch", "Gl"]);
        assert!(fonts.families("Other").is_empty());
        for _ in 0..100 {
            fonts.add("Look", "a.ttf", &good);
        }
        assert_eq!(fonts.all.len(), MAX_FONTS);
        fonts.remove("Look");
        assert!(fonts.all.is_empty());
        // Too large by itself, then too many bytes in all.
        let large = |size| [good.clone(), vec![0; size - good.len()]].concat();
        fonts.add("Look", "a.ttf", &large(MAX_FONT + 1));
        assert!(fonts.all.is_empty());
        for _ in 0..5 {
            fonts.add("Look", "a.ttf", &large(MAX_FONT));
        }
        assert_eq!(fonts.all.len(), 4);
    }
}
