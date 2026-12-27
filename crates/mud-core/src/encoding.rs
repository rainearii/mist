//! Server text codecs. Only ASCII-compatible, stateless encodings can
//! share a byte stream with the terminal parser's escape sequences.
use encoding_rs::Encoding;

#[path = "server_encodings.rs"]
mod labels;
mod legacy;
pub use labels::{canonical, SERVER_ENCODINGS};
pub(crate) use legacy::table as legacy_table;

/// Reject unrepresentable input instead of transmitting replacement text.
/// ASCII and Latin-1 are distinct from the web standard's Windows-1252.
pub fn encode(label: &str, text: &str) -> Option<Vec<u8>> {
    match canonical(label)? {
        "ASCII" => text.is_ascii().then(|| text.as_bytes().to_vec()),
        "ISO-8859-1" => text.chars().map(|c| u8::try_from(c as u32).ok()).collect(),
        name => {
            if let Some(table) = legacy_table(name) {
                return legacy::encode(table, text);
            }
            let (data, _, errors) = Encoding::for_label(name.as_bytes())?.encode(text);
            (!errors).then(|| data.into_owned())
        }
    }
}

#[test]
fn server_codecs_are_bidirectional() {
    for name in SERVER_ENCODINGS {
        assert!(crate::TextDecoder::for_label(name).is_some(), "{name}");
        assert_eq!(encode(name, "look"), Some(b"look".to_vec()), "{name}");
    }
    assert_eq!(encode("UTF-16", "look"), None);
    assert_eq!(encode("ASCII", "é"), None);
    assert_eq!(encode("latin1", "€"), None);
    assert_eq!(encode("windows-1252", "€"), Some(vec![128]));
    assert_eq!(encode("windows-1252", "🙂"), None);
}

#[test]
fn legacy_code_pages_round_trip_all_assigned_high_bytes() {
    use crate::{TBuffer, TextDecoder};

    for (name, unused) in [
        ("CP437", &[][..]),
        ("CP667", &[]),
        ("CP737", &[]),
        ("CP869", &[0x80, 0x81, 0x82, 0x83, 0x84, 0x85, 0x93, 0x94]),
        ("MEDIEVIA", &[0x91, 0xff]),
    ] {
        let mut buffer = TBuffer::new();
        buffer.set_decoder(TextDecoder::for_label(name).unwrap());
        let high: Vec<u8> = (0x80..=0xff).collect();
        for chunk in high.chunks(7) {
            buffer.feed_text_with(chunk, &mut |_, _| panic!("unexpected line end for {name}"));
        }
        let decoded = buffer.pending_line();
        assert_eq!(decoded.chars().count(), high.len());
        assert_eq!(buffer.pending_format().len(), high.len());
        for (byte, ch) in high.into_iter().zip(decoded.chars()) {
            let encoded = encode(name, &ch.to_string());
            if unused.contains(&byte) {
                assert_eq!(ch, char::REPLACEMENT_CHARACTER, "{name} {byte:#x}");
                assert_eq!(encoded, None);
            } else {
                assert_eq!(encoded, Some(vec![byte]), "{name} {byte:#x}");
            }
        }
        assert_eq!(encode(name, "look 🌙"), None);
    }
}

#[test]
fn legacy_names_and_distinctive_glyphs_match_mudlet() {
    use crate::{TBuffer, TextDecoder};
    for (name, alias, text, bytes) in [
        ("CP437", "IBM437", "Çüé┌─┐", &b"\x80\x81\x82\xda\xc4\xbf"[..]),
        ("CP667", "Mazovia", "łąćźż", b"\x92\x86\x8d\xa6\xa7"),
        ("CP737", "737", "ΑΒΓΩω", b"\x80\x81\x82\x97\xe0"),
        // Mudlet defines the euro at 0x87, absent from some CP869 tables.
        ("CP869", "cp-gr", "€ΑΒΓΩω", b"\x87\xa4\xa5\xa6\xd5\xfa"),
        ("MEDIEVIA", "m_medievia", "╭\u{e100}⚔☠⇧♠", b"\x81\x84\x9a\xe3\xec\xfe"),
    ] {
        assert_eq!(canonical(&format!("M_{name}")), Some(name));
        assert_eq!(canonical(alias), Some(name));
        assert_eq!(encode(alias, text).as_deref(), Some(bytes));
        let mut buffer = TBuffer::new();
        buffer.set_decoder(TextDecoder::for_label(alias).unwrap());
        buffer.feed(bytes, true);
        assert_eq!(buffer.pending_line(), text);
    }
}

#[test]
fn upstream_cp850_and_big5_hkscs_names_and_characters() {
    use crate::{TBuffer, TextDecoder};
    for (label, bytes, text) in [
        ("CP850", b"\x86\x9b".as_slice(), "åø"),
        ("BIG5-HKSCS", b"\xa7\x41", "你"),
    ] {
        let mut buffer = TBuffer::new();
        buffer.set_decoder(TextDecoder::for_label(label).unwrap());
        buffer.feed_text_with(bytes, &mut |_, _| unreachable!());
        assert_eq!(buffer.pending_line(), text);
        assert_eq!(encode(label, text).unwrap(), bytes);
    }
    assert_eq!(canonical("Big5"), Some("Big5"));
}
