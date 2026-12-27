//! Rasterise Lua image labels at the requested zoom, within Mist's static
//! PNG limits. Neither source dimensions nor zoom are trusted.
use super::{valid_label_png, MAX_LABEL_PNG_BYTES};
use std::io::Cursor;

pub(super) struct Image {
    pub(super) width: usize,
    pub(super) height: usize,
    pub(super) color: png::ColorType,
    pub(super) data: Vec<u8>,
}

pub(super) fn read_png(bytes: &[u8]) -> Option<Image> {
    if !valid_label_png(bytes) {
        return None;
    }
    let mut decoder = png::Decoder::new_with_limits(Cursor::new(bytes), png::Limits { bytes: 8 * 1024 * 1024 });
    decoder.set_ignore_iccp_chunk(true);
    decoder.set_ignore_text_chunk(true);
    decoder.set_transformations(png::Transformations::normalize_to_color8());
    let mut reader = decoder.read_info().ok()?;
    let mut data = vec![0; reader.output_buffer_size()?];
    let frame = reader.next_frame(&mut data).ok()?;
    Some(Image {
        width: frame.width as usize,
        height: frame.height as usize,
        color: frame.color_type,
        data,
    })
}

// Read literal XPM3 rows only. No C escapes, includes, or extensions.
fn read_xpm(bytes: &[u8]) -> Option<Image> {
    let text = std::str::from_utf8(bytes)
        .ok()?
        .trim_start()
        .strip_prefix("/* XPM */")?;
    let (_, body) = text.split_once('{')?;
    let mut lines = body.lines().map(str::trim).filter(|s| !s.is_empty());
    let mut row = || {
        let line = lines.next()?.strip_prefix('"')?;
        let (value, tail) = line.split_once('"')?;
        matches!(tail.trim(), "," | "" | "};").then_some(value.as_bytes())
    };
    let mut header = std::str::from_utf8(row()?).ok()?.split_ascii_whitespace();
    let mut number = || header.next()?.parse::<usize>().ok();
    let (width, height, count, cpp) = (number()?, number()?, number()?, number()?);
    if header.next().is_some()
        || !(1..=4096).contains(&width)
        || !(1..=4096).contains(&height)
        || !(1..=4096).contains(&count)
        || !(1..=4).contains(&cpp)
        || width * height > 4_194_304
    {
        return None;
    }
    let mut palette = std::collections::HashMap::new();
    for _ in 0..count {
        let (key, spec) = row()?.split_at_checked(cpp)?;
        let mut words = std::str::from_utf8(spec).ok()?.split_ascii_whitespace();
        if words.next()? != "c" {
            return None;
        }
        let value = words.next()?;
        let color = if value.eq_ignore_ascii_case("none") {
            [0, 0, 0, 0]
        } else {
            let hex = value.strip_prefix('#')?;
            if hex.len() != 6 || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
                return None;
            }
            let [_, r, g, b] = u32::from_str_radix(hex, 16).ok()?.to_be_bytes();
            [r, g, b, 255]
        };
        if words.next().is_some() || palette.insert(key, color).is_some() {
            return None;
        }
    }
    let mut data = Vec::with_capacity(width * height * 4);
    for _ in 0..height {
        let line = row()?;
        if line.len() != width * cpp {
            return None;
        }
        for token in line.chunks_exact(cpp) {
            data.extend_from_slice(palette.get(token)?);
        }
    }
    Some(Image {
        width,
        height,
        color: png::ColorType::Rgba,
        data,
    })
}

pub fn label_image(bytes: &[u8], width: f32, height: f32, zoom: f32) -> Option<Vec<u8>> {
    if bytes.len() > MAX_LABEL_PNG_BYTES || ![width, height, zoom].into_iter().all(|v| v.is_finite() && v > 0.) {
        return None;
    }
    let source = read_png(bytes).or_else(|| read_xpm(bytes))?;
    let w = f64::from(width) * f64::from(zoom);
    let h = f64::from(height) * f64::from(zoom);
    let scale = 1f64.min(4096. / w.max(h)).min((4_194_304. / (w * h)).sqrt());
    let rounded = |v: f64| (v * scale).round().clamp(1., 4096.) as usize;
    let w = rounded(w);
    let h = rounded(h).min(4_194_304 / w);
    let channels = source.color.samples();
    let mut pixels = Vec::with_capacity(w * h * channels);
    for y in 0..h {
        let row = ((2 * y + 1) * source.height / (2 * h)) * source.width;
        for x in 0..w {
            let start = (row + (2 * x + 1) * source.width / (2 * w)) * channels;
            pixels.extend_from_slice(&source.data[start..start + channels]);
        }
    }
    let mut out = Vec::new();
    let mut encoder = png::Encoder::new(&mut out, w as u32, h as u32);
    encoder.set_color(source.color);
    encoder.set_depth(png::BitDepth::Eight);
    encoder.set_compression(png::Compression::Fast);
    let mut writer = encoder.write_header().ok()?;
    writer.write_image_data(&pixels).ok()?;
    writer.finish().ok()?;
    (out.len() <= MAX_LABEL_PNG_BYTES).then_some(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn xpm_labels_scale_colors_and_reject_invalid_rows() {
        let xpm = "/* XPM */\nstatic char *example[]={\n\"2 1 2 1\",\n\"a c #ff0080\",\n\"b c None\",\n\"ab\"};";
        let png = label_image(xpm.as_bytes(), 2., 1., 2.).unwrap();
        let image = read_png(&png).unwrap();
        assert_eq!((image.width, image.height), (4, 2));
        assert_eq!(
            &image.data[..16],
            &[255, 0, 128, 255, 255, 0, 128, 255, 0, 0, 0, 0, 0, 0, 0, 0]
        );
        for bad in ["ac", "a", "abc"] {
            assert!(label_image(xpm.replace("ab", bad).as_bytes(), 2., 1., 2.).is_none());
        }
        assert!(label_image(xpm.replace("2 1 2 1", "9999999999 1 2 1").as_bytes(), 2., 1., 2.).is_none());
    }
}
