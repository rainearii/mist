//! The parts of Qt's `QDataStream` wire format (version `Qt_5_12`) that
//! Mudlet's binary map files use: big-endian integers, doubles for every
//! floating point value, UTF-16 strings and Qt's container layouts.

use std::collections::BTreeMap;

use crate::tchar::Color;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReadError {
    /// The data ended inside a value.
    PastEnd,
    /// A value that cannot be right (odd string length, bad image).
    Corrupt,
    TooManyRooms,
    TooManyAreas,
}

pub type Read<T> = Result<T, ReadError>;

/// `QFont` as the stream carries it. Mudlet stores the map symbol font this
/// way; the fields are kept so that a file saved again holds the same font.
#[derive(Clone, Debug, PartialEq)]
pub struct QFont {
    pub family: String,
    pub style_name: String,
    pub point_size: f64,
    pub pixel_size: i32,
    pub style_hint: u8,
    pub style_strategy: u16,
    /// Qt 5 scale: 50 normal, 75 bold.
    pub weight: u8,
    /// See the `FONT_*` constants.
    pub bits: u8,
    pub stretch: u16,
    pub extended_bits: u8,
    pub letter_spacing: i32,
    pub word_spacing: i32,
    pub hinting_preference: u8,
    pub capitalization: u8,
}

pub const FONT_ITALIC: u8 = 0x01;
pub const FONT_UNDERLINE: u8 = 0x02;
pub const FONT_STRIKEOUT: u8 = 0x04;
pub const FONT_FIXED_PITCH: u8 = 0x08;
pub const FONT_KERNING: u8 = 0x10;

impl QFont {
    /// `QFont(family, pointSize, QFont::Normal)`.
    pub fn new(family: &str, point_size: f64) -> QFont {
        QFont {
            family: family.to_owned(),
            style_name: String::new(),
            point_size,
            pixel_size: -1,
            style_hint: 5,     // QFont::AnyStyle
            style_strategy: 1, // QFont::PreferDefault
            weight: 50,
            bits: FONT_KERNING,
            stretch: 0,
            extended_bits: 0,
            letter_spacing: 0,
            word_spacing: 0,
            hinting_preference: 0,
            capitalization: 0,
        }
    }

    /// The first ten fields of `QFont::toString()`, the form Mudlet keeps
    /// in the map's user data for files older than version 19.
    pub fn to_description(&self) -> String {
        self.describe_weight(u32::from(self.weight))
    }

    fn describe_weight(&self, weight: u32) -> String {
        let bit = |mask: u8| u8::from(self.bits & mask != 0);
        format!(
            "{},{},{},{},{},{},{},{},{},0",
            self.family,
            self.point_size,
            self.pixel_size,
            self.style_hint,
            weight,
            bit(FONT_ITALIC),
            bit(FONT_UNDERLINE),
            bit(FONT_STRIKEOUT),
            bit(FONT_FIXED_PITCH),
        )
    }

    /// Qt 6 JSON descriptions use OpenType weights and include spacing
    /// and strategy. Keep the ten-field legacy binary fallback separate.
    pub(super) fn json_description(&self) -> String {
        let weight = (100..=900)
            .step_by(100)
            .min_by_key(|&w| open_type_weight_to_legacy(w).abs_diff(self.weight))
            .unwrap();
        let mut description = format!(
            "{},{},{},{},{},{},{}",
            self.describe_weight(weight),
            self.capitalization,
            (self.extended_bits >> 1) & 1,
            f64::from(self.letter_spacing) / 64.,
            f64::from(self.word_spacing) / 64.,
            self.stretch,
            self.style_strategy
        );
        if !self.style_name.is_empty() {
            description.push(',');
            description.push_str(&self.style_name);
        }
        description
    }

    /// `QFont::fromString()` for the ten field form; the font is left alone
    /// when there are fewer fields.
    pub fn set_from_description(&mut self, description: &str) -> bool {
        let fields: Vec<&str> = description.split(',').map(str::trim).collect();
        if fields.len() < 10 {
            return false;
        }
        self.family = fields[0].to_owned();
        self.point_size = fields[1].parse().unwrap_or(self.point_size);
        self.pixel_size = fields[2].parse().unwrap_or(self.pixel_size);
        self.style_hint = fields[3].parse().unwrap_or(self.style_hint);
        self.weight = match fields[4].parse::<u32>() {
            Ok(w) if w <= 99 => w as u8,
            Ok(w) => open_type_weight_to_legacy(w),
            Err(_) => self.weight,
        };
        self.bits &= !(FONT_ITALIC | FONT_UNDERLINE | FONT_STRIKEOUT | FONT_FIXED_PITCH);
        for (i, mask) in [
            (5, FONT_ITALIC),
            (6, FONT_UNDERLINE),
            (7, FONT_STRIKEOUT),
            (8, FONT_FIXED_PITCH),
        ] {
            if fields[i].parse::<i32>().unwrap_or(0) != 0 {
                self.bits |= mask;
            }
        }
        if fields.len() >= 16 {
            // QDataStream stores letter and word spacing as fixed-point
            // numbers with six fractional bits.
            let spacing = |s: &str| {
                s.parse::<f64>()
                    .ok()
                    .filter(|v| v.is_finite())
                    .map_or(0, |v| (v * 64.).round() as i32)
            };
            self.capitalization = fields[10].parse().unwrap_or_default();
            self.extended_bits = (self.extended_bits & !2) | (u8::from(fields[11] == "1") << 1);
            self.letter_spacing = spacing(fields[12]);
            self.word_spacing = spacing(fields[13]);
            self.stretch = fields[14].parse().unwrap_or_default();
            self.style_strategy = fields[15].parse().unwrap_or(self.style_strategy);
            self.style_name = fields[16..].join(",");
        }
        true
    }
}

/// Qt 6 weights (100 to 900) on the Qt 5 scale the stream uses.
fn open_type_weight_to_legacy(weight: u32) -> u8 {
    match weight {
        0..=149 => 0,
        150..=249 => 12,
        250..=349 => 25,
        350..=449 => 50,
        450..=549 => 57,
        550..=649 => 63,
        650..=749 => 75,
        750..=849 => 81,
        _ => 87,
    }
}

pub struct Reader<'a> {
    data: &'a [u8],
    pos: usize,
}

impl<'a> Reader<'a> {
    pub fn new(data: &'a [u8]) -> Reader<'a> {
        Reader { data, pos: 0 }
    }

    pub fn at_end(&self) -> bool {
        self.pos >= self.data.len()
    }

    pub fn position(&self) -> usize {
        self.pos
    }

    fn take(&mut self, n: usize) -> Read<&'a [u8]> {
        let end = self
            .pos
            .checked_add(n)
            .filter(|&e| e <= self.data.len())
            .ok_or(ReadError::PastEnd)?;
        let bytes = &self.data[self.pos..end];
        self.pos = end;
        Ok(bytes)
    }

    fn array<const N: usize>(&mut self) -> Read<[u8; N]> {
        Ok(self.take(N)?.try_into().expect("take returns N bytes"))
    }

    pub fn u8(&mut self) -> Read<u8> {
        Ok(self.take(1)?[0])
    }

    pub fn i8(&mut self) -> Read<i8> {
        Ok(self.u8()? as i8)
    }

    pub fn bool(&mut self) -> Read<bool> {
        Ok(self.u8()? != 0)
    }

    pub fn u16(&mut self) -> Read<u16> {
        Ok(u16::from_be_bytes(self.array()?))
    }

    pub fn u32(&mut self) -> Read<u32> {
        Ok(u32::from_be_bytes(self.array()?))
    }

    pub fn i32(&mut self) -> Read<i32> {
        Ok(i32::from_be_bytes(self.array()?))
    }

    /// `double`, and also `float` and `qreal`: the stream writes all three
    /// with double precision.
    pub fn f64(&mut self) -> Read<f64> {
        Ok(f64::from_be_bytes(self.array()?))
    }

    /// `QString`; a null string reads as an empty one.
    pub fn string(&mut self) -> Read<String> {
        self.utf16_units().map(|units| String::from_utf16_lossy(&units))
    }

    pub(super) fn room_name(&mut self) -> Read<String> {
        // Preserve embedded NULs for binary resaves. Only Lua getters
        // use NUL-terminated names. Ignore isolated surrogate units.
        Ok(char::decode_utf16(self.utf16_units()?).flatten().collect())
    }

    fn utf16_units(&mut self) -> Read<Vec<u16>> {
        let bytes = self.u32()?;
        if bytes == u32::MAX {
            return Ok(Vec::new());
        }
        if bytes % 2 != 0 {
            return Err(ReadError::Corrupt);
        }
        let raw = self.take(bytes as usize)?;
        let units: Vec<u16> = raw.as_chunks::<2>().0.iter().map(|c| u16::from_be_bytes(*c)).collect();
        Ok(units)
    }

    /// `QColor`; `None` for an invalid colour, and for the HSL and extended
    /// RGB forms, which are not converted.
    pub fn color(&mut self) -> Read<Option<Color>> {
        let spec = self.i8()?;
        let a = self.u16()?;
        let v = [self.u16()?, self.u16()?, self.u16()?, self.u16()?];
        let rgb16 = match spec {
            1 => Some([v[0], v[1], v[2]]),
            2 => Some(hsv_to_rgb(v[0], v[1], v[2])),
            3 => {
                let part = |c: u16| ((65535 - u32::from(c)) * (65535 - u32::from(v[3])) / 65535) as u16;
                Some([part(v[0]), part(v[1]), part(v[2])])
            }
            _ => None,
        };
        Ok(rgb16.map(|[r, g, b]| Color {
            r: (r >> 8) as u8,
            g: (g >> 8) as u8,
            b: (b >> 8) as u8,
            a: (a >> 8) as u8,
        }))
    }

    /// `QPointF`.
    pub fn point(&mut self) -> Read<(f64, f64)> {
        Ok((self.f64()?, self.f64()?))
    }

    /// `QVector3D`.
    pub fn vector3d(&mut self) -> Read<(f32, f32, f32)> {
        Ok((self.f64()? as f32, self.f64()? as f32, self.f64()? as f32))
    }

    /// `QPixmap`: the encoded PNG, empty for a null pixmap. The stream does
    /// not say how long the image is, so its chunks are walked to the end.
    /// Mist caps the whole encoded PNG at 2 MiB before copying it. Mudlet
    /// e78d575 sets a 4096² pixel budget for image labels in TMap.cpp but
    /// has no corresponding encoded byte cap in its binary loader. Follow
    /// its stream failure handling for oversized data so a failed import
    /// preserves the active map and never silently discards a label.
    pub fn pixmap(&mut self) -> Read<Vec<u8>> {
        self.pixmap_limited(super::MAX_LABEL_PNG_BYTES)
    }

    fn pixmap_limited(&mut self, limit: usize) -> Read<Vec<u8>> {
        if self.i32()? == 0 {
            return Ok(Vec::new());
        }
        let start = self.pos;
        if self.take(8)? != b"\x89PNG\r\n\x1a\n" {
            return Err(ReadError::Corrupt);
        }
        loop {
            let length = self.u32()? as usize;
            let kind: [u8; 4] = self.array()?;
            // Include the signature, previous chunks, current header and CRC.
            let used = self.pos - start;
            if length.checked_add(4).is_none_or(|n| n > limit.saturating_sub(used)) {
                return Err(ReadError::Corrupt);
            }
            self.take(length)?;
            self.take(4)?;
            if &kind == b"IEND" {
                return Ok(self.data[start..self.pos].to_vec());
            }
        }
    }

    pub fn font(&mut self) -> Read<QFont> {
        let family = self.string()?;
        let style_name = self.string()?;
        let point_size = self.f64()?;
        let pixel_size = self.i32()?;
        let style_hint = self.u8()?;
        let style_strategy = self.u16()?;
        self.u8()?; // always 0 (once the character set)
        Ok(QFont {
            family,
            style_name,
            point_size,
            pixel_size,
            style_hint,
            style_strategy,
            weight: self.u8()?,
            bits: self.u8()?,
            stretch: self.u16()?,
            extended_bits: self.u8()?,
            letter_spacing: self.i32()?,
            word_spacing: self.i32()?,
            hinting_preference: self.u8()?,
            capitalization: self.u8()?,
        })
    }

    /// `QList<T>` and `QSet<T>`.
    pub fn list<T>(&mut self, item: impl Fn(&mut Self) -> Read<T>) -> Read<Vec<T>> {
        let count = self.u32()?;
        let mut out = Vec::new();
        for _ in 0..count {
            out.push(item(self)?);
        }
        Ok(out)
    }

    /// `QMap<K, V>`, `QHash<K, V>` and the multi forms, as stored.
    pub fn pairs<K, V>(
        &mut self,
        key: impl Fn(&mut Self) -> Read<K>,
        value: impl Fn(&mut Self) -> Read<V>,
    ) -> Read<Vec<(K, V)>> {
        let count = self.u32()?;
        let mut out = Vec::new();
        for _ in 0..count {
            let k = key(self)?;
            out.push((k, value(self)?));
        }
        Ok(out)
    }

    /// `QMap<K, V>` and `QHash<K, V>`. As in Qt, where a key is stored more
    /// than once its last value stays.
    pub fn map<K: Ord, V>(
        &mut self,
        key: impl Fn(&mut Self) -> Read<K>,
        value: impl Fn(&mut Self) -> Read<V>,
    ) -> Read<BTreeMap<K, V>> {
        // One by one: a file can hold the same small entry very many times.
        let count = self.u32()?;
        let mut out = BTreeMap::new();
        for _ in 0..count {
            let k = key(self)?;
            out.insert(k, value(self)?);
        }
        Ok(out)
    }

    /// The names of the areas. The count is checked before any is read.
    pub(super) fn area_names(&mut self, limit: usize) -> Read<BTreeMap<i32, String>> {
        let mut count = Reader { ..*self };
        if count.u32()? as usize > limit {
            return Err(ReadError::TooManyAreas);
        }
        self.map(Self::i32, Self::string)
    }

    pub fn int_map(&mut self) -> Read<BTreeMap<i32, i32>> {
        self.map(Self::i32, Self::i32)
    }

    pub fn string_map(&mut self) -> Read<BTreeMap<String, String>> {
        self.map(Self::string, Self::string)
    }

    pub fn string_int_map(&mut self) -> Read<BTreeMap<String, i32>> {
        self.map(Self::string, Self::i32)
    }

    pub fn int_list(&mut self) -> Read<Vec<i32>> {
        self.list(Self::i32)
    }
}

/// `QColor::toRgb()` for a colour kept as HSV (hue in 1/100 degree,
/// 0xFFFF for none; the rest 0 to 0xFFFF).
fn hsv_to_rgb(hue: u16, saturation: u16, value: u16) -> [u16; 3] {
    if saturation == 0 || hue == u16::MAX {
        return [value; 3];
    }
    let h = if hue == 36000 { 0.0 } else { f64::from(hue) / 6000.0 };
    let s = f64::from(saturation) / 65535.0;
    let v = f64::from(value) / 65535.0;
    let i = h as i32;
    let f = h - f64::from(i);
    let p = v * (1.0 - s);
    let (r, g, b) = if i & 1 == 1 {
        let q = v * (1.0 - s * f);
        match i {
            1 => (q, v, p),
            3 => (p, q, v),
            _ => (v, p, q),
        }
    } else {
        let t = v * (1.0 - s * (1.0 - f));
        match i {
            0 => (v, t, p),
            2 => (p, v, t),
            _ => (t, p, v),
        }
    };
    [r, g, b].map(|c| (c * 65535.0).round() as u16)
}

#[derive(Default)]
pub struct Writer {
    out: Vec<u8>,
}

impl Writer {
    pub fn new() -> Writer {
        Writer::default()
    }

    pub fn into_bytes(self) -> Vec<u8> {
        self.out
    }

    pub fn u8(&mut self, v: u8) {
        self.out.push(v);
    }

    pub fn i8(&mut self, v: i8) {
        self.out.push(v as u8);
    }

    pub fn bool(&mut self, v: bool) {
        self.out.push(u8::from(v));
    }

    pub fn u16(&mut self, v: u16) {
        self.out.extend_from_slice(&v.to_be_bytes());
    }

    pub fn u32(&mut self, v: u32) {
        self.out.extend_from_slice(&v.to_be_bytes());
    }

    pub fn i32(&mut self, v: i32) {
        self.out.extend_from_slice(&v.to_be_bytes());
    }

    pub fn f64(&mut self, v: f64) {
        self.out.extend_from_slice(&v.to_be_bytes());
    }

    /// A container's entry count.
    pub fn count(&mut self, n: usize) {
        self.u32(n as u32);
    }

    /// `QString`; an empty one as a null string, which is what Mudlet's
    /// unset strings are in its files.
    pub fn string(&mut self, s: &str) {
        if s.is_empty() {
            self.u32(u32::MAX);
            return;
        }
        let start = self.out.len();
        self.u32(0);
        for unit in s.encode_utf16() {
            self.u16(unit);
        }
        let bytes = (self.out.len() - start - 4) as u32;
        self.out[start..start + 4].copy_from_slice(&bytes.to_be_bytes());
    }

    pub fn color(&mut self, color: Option<Color>) {
        match color {
            None => {
                // An invalid QColor: no spec, opaque black.
                self.i8(0);
                for v in [0xFFFF, 0, 0, 0, 0] {
                    self.u16(v);
                }
            }
            Some(c) => {
                self.i8(1);
                for v in [c.a, c.r, c.g, c.b] {
                    self.u16(u16::from(v) * 0x101);
                }
                self.u16(0);
            }
        }
    }

    pub fn point(&mut self, p: (f64, f64)) {
        self.f64(p.0);
        self.f64(p.1);
    }

    pub fn vector3d(&mut self, v: (f32, f32, f32)) {
        self.f64(f64::from(v.0));
        self.f64(f64::from(v.1));
        self.f64(f64::from(v.2));
    }

    /// `png` is an encoded PNG, or empty for a null pixmap.
    pub fn pixmap(&mut self, png: &[u8]) {
        self.i32(i32::from(!png.is_empty()));
        self.out.extend_from_slice(png);
    }

    pub fn font(&mut self, font: &QFont) {
        self.string(&font.family);
        self.string(&font.style_name);
        self.f64(font.point_size);
        self.i32(font.pixel_size);
        self.u8(font.style_hint);
        self.u16(font.style_strategy);
        self.u8(0);
        self.u8(font.weight);
        self.u8(font.bits);
        self.u16(font.stretch);
        self.u8(font.extended_bits);
        self.i32(font.letter_spacing);
        self.i32(font.word_spacing);
        self.u8(font.hinting_preference);
        self.u8(font.capitalization);
    }

    pub fn int_list<'i>(&mut self, items: impl ExactSizeIterator<Item = &'i i32>) {
        self.count(items.len());
        for &v in items {
            self.i32(v);
        }
    }

    pub fn int_map(&mut self, map: &BTreeMap<i32, i32>) {
        self.count(map.len());
        for (&k, &v) in map {
            self.i32(k);
            self.i32(v);
        }
    }

    pub fn string_map(&mut self, map: &BTreeMap<String, String>) {
        self.count(map.len());
        for (k, v) in map {
            self.string(k);
            self.string(v);
        }
    }

    pub fn string_int_map(&mut self, map: &BTreeMap<String, i32>) {
        self.count(map.len());
        for (k, &v) in map {
            self.string(k);
            self.i32(v);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scalars_and_strings_match_qt_bytes() {
        let mut w = Writer::new();
        w.i32(20);
        w.string("né");
        w.bool(true);
        w.f64(1.5);
        let bytes = w.into_bytes();
        assert_eq!(
            bytes,
            [0, 0, 0, 20, 0, 0, 0, 4, 0, b'n', 0, 0xE9, 1, 0x3F, 0xF8, 0, 0, 0, 0, 0, 0]
        );
        let mut r = Reader::new(&bytes);
        assert_eq!(r.i32(), Ok(20));
        assert_eq!(r.string().as_deref(), Ok("né"));
        assert_eq!(r.bool(), Ok(true));
        assert_eq!(r.f64(), Ok(1.5));
        assert!(r.at_end());
        assert_eq!(r.u8(), Err(ReadError::PastEnd));
    }

    #[test]
    fn null_and_odd_strings() {
        assert_eq!(Reader::new(&[0xFF; 4]).string().as_deref(), Ok(""));
        assert_eq!(Reader::new(&[0, 0, 0, 3, 0, 65, 0]).string(), Err(ReadError::Corrupt));
        assert_eq!(Reader::new(&[0, 0, 0, 4, 0, 65]).string(), Err(ReadError::PastEnd));
    }

    #[test]
    fn colors() {
        let mut w = Writer::new();
        w.color(Some(Color {
            r: 255,
            g: 128,
            b: 0,
            a: 255,
        }));
        w.color(None);
        let bytes = w.into_bytes();
        assert_eq!(&bytes[..11], [1, 0xFF, 0xFF, 0xFF, 0xFF, 0x80, 0x80, 0, 0, 0, 0]);
        let mut r = Reader::new(&bytes);
        assert_eq!(
            r.color(),
            Ok(Some(Color {
                r: 255,
                g: 128,
                b: 0,
                a: 255
            }))
        );
        assert_eq!(r.color(), Ok(None));
        // HSV: pure green (120 degrees), full saturation and value.
        let hsv = [2, 0xFF, 0xFF, 0x2E, 0xE0, 0xFF, 0xFF, 0xFF, 0xFF, 0, 0];
        assert_eq!(Reader::new(&hsv).color(), Ok(Some(Color::rgb(0, 255, 0))));
    }

    #[test]
    fn pixmap_limit_includes_signature_chunks_and_iend() {
        let mut png = Vec::new();
        {
            let encoder = png::Encoder::new(&mut png, 1, 1);
            let mut writer = encoder.write_header().unwrap();
            writer.write_image_data(&[7]).unwrap();
            writer.finish().unwrap();
        }
        assert!(super::super::valid_label_png(&png));
        let mut w = Writer::new();
        w.pixmap(&png);
        w.i32(42);
        let bytes = w.into_bytes();
        let mut exact = Reader::new(&bytes);
        assert_eq!(exact.pixmap_limited(png.len()).unwrap(), png);
        assert_eq!(exact.i32(), Ok(42));
        assert_eq!(
            Reader::new(&bytes).pixmap_limited(png.len() - 1),
            Err(ReadError::Corrupt)
        );
    }

    #[test]
    fn pixmap_limit_rejects_oversized_chunk_before_reading_payload() {
        let mut w = Writer::new();
        w.pixmap(b"\x89PNG\r\n\x1a\n\x00\x20\x00\x00IDAT");
        let bytes = w.into_bytes();
        assert_eq!(Reader::new(&bytes).pixmap(), Err(ReadError::Corrupt));
    }

    #[test]
    fn pixmap_is_delimited_by_its_chunks() {
        let mut png = b"\x89PNG\r\n\x1a\n".to_vec();
        png.extend_from_slice(&[0, 0, 0, 2, b'I', b'D', b'A', b'T', 7, 7, 1, 2, 3, 4]);
        png.extend_from_slice(&[0, 0, 0, 0, b'I', b'E', b'N', b'D', 1, 2, 3, 4]);
        let mut w = Writer::new();
        w.pixmap(&png);
        w.pixmap(&[]);
        w.i32(9);
        let bytes = w.into_bytes();
        let mut r = Reader::new(&bytes);
        assert_eq!(r.pixmap(), Ok(png));
        assert_eq!(r.pixmap(), Ok(Vec::new()));
        assert_eq!(r.i32(), Ok(9));
        assert_eq!(
            Reader::new(&[0, 0, 0, 1, 1, 2, 3, 4, 5, 6, 7, 8]).pixmap(),
            Err(ReadError::Corrupt)
        );
    }

    #[test]
    fn font_round_trip_and_description() {
        let mut font = QFont::new("Bitstream Vera Sans Mono", 12.0);
        let mut w = Writer::new();
        w.font(&font);
        let bytes = w.into_bytes();
        assert_eq!(Reader::new(&bytes).font(), Ok(font.clone()));
        assert_eq!(font.to_description(), "Bitstream Vera Sans Mono,12,-1,5,50,0,0,0,0,0");
        assert!(font.set_from_description("DejaVu Sans,10,-1,5,700,1,0,0,0,0"));
        assert_eq!(
            (font.family.as_str(), font.point_size, font.weight),
            ("DejaVu Sans", 10.0, 75)
        );
        assert_eq!(font.bits, FONT_KERNING | FONT_ITALIC);
        assert!(!font.set_from_description(""));
        let qt6 = "Bitstream Vera Sans Mono,12,-1,5,400,0,0,0,0,0,0,1,1.5,2,95,200,Book";
        assert!(font.set_from_description(qt6));
        assert_eq!(font.json_description(), qt6);
        assert_eq!((font.letter_spacing, font.word_spacing), (96, 128));
    }
}
