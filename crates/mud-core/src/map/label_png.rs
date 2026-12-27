//! Bounds for map labels and profile icons accepted from Lua or sent to the renderer.
//! The map codecs may still round-trip other pixmaps without decoding them.
use std::io::Cursor;

pub const MAX_LABEL_PNG_BYTES: usize = 2 * 1024 * 1024;

/// Binary maps delimit a pixmap by its first IEND. Reject trailing content
/// so a Lua-created label cannot change the framing of the next map record.
fn bounded_static_png(bytes: &[u8]) -> bool {
    if bytes.len() > MAX_LABEL_PNG_BYTES || !bytes.starts_with(b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR") {
        return false;
    }
    let mut chunks = &bytes[8..];
    while let Some((length, rest)) = chunks.split_first_chunk::<4>() {
        let len = u32::from_be_bytes(*length) as usize;
        if len > MAX_LABEL_PNG_BYTES {
            return false;
        }
        let Some(next) = rest.get(len + 8..) else { return false };
        match &rest[..4] {
            b"IEND" => return len == 0 && next.is_empty(),
            b"acTL" | b"fcTL" | b"fdAT" => return false,
            _ => chunks = next,
        }
    }
    false
}

/// Validate the entire image before accepting it, decoding a row at a time.
pub fn valid_label_png(bytes: &[u8]) -> bool {
    if !bounded_static_png(bytes) {
        return false;
    }
    let mut decoder = png::Decoder::new_with_limits(Cursor::new(bytes), png::Limits { bytes: 8 * 1024 * 1024 });
    decoder.set_ignore_iccp_chunk(true);
    decoder.set_ignore_text_chunk(true);
    let Ok(info) = decoder.read_header_info() else {
        return false;
    };
    if info.width > 4096 || info.height > 4096 || info.width * info.height > 4_194_304 {
        return false;
    }
    let Ok(mut reader) = decoder.read_info() else {
        return false;
    };
    loop {
        match reader.next_row() {
            Ok(Some(_)) => {}
            Ok(None) => return reader.finish().is_ok(),
            Err(_) => return false,
        }
    }
}

/// Use the same static PNG decoder for profile icons, with a smaller pixel budget.
pub fn valid_icon_png(bytes: &[u8]) -> bool {
    let Some(header) = bytes.get(16..24) else {
        return false;
    };
    let width = u32::from_be_bytes(header[..4].try_into().unwrap());
    let height = u32::from_be_bytes(header[4..].try_into().unwrap());
    width <= 512 && height <= 512 && valid_label_png(bytes)
}
