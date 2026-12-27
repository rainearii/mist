//! Cluster widths against Mudlet's `getGraphemeWidth` (TTextProperties.h).

use mud_core::wrap::{ambiguous_cell, display_columns, fits_unwrapped};

/// `expected` is the Mudlet value with the ambiguous-wide setting `wide`.
fn check(glyph: &str, wide: bool, expected: usize, why: &str) {
    assert_eq!(display_columns(glyph, wide), expected, "{glyph:?} wide={wide}: {why}");
}

fn both(glyph: &str, expected: usize, why: &str) {
    check(glyph, false, expected, why);
    check(glyph, true, expected, why);
}

#[test]
fn symbols_mudlet_forces_wide_without_vs16() {
    both("\u{2764}", 2, "Mudlet 2: codepointWidth hard-codes U+2764");
    both("\u{2318}", 2, "Mudlet 2: codepointWidth hard-codes U+2318");
    both("\u{1f6e1}", 2, "Mudlet 2: codepointWidth hard-codes U+1F6E1");
    both("\u{2764}\u{fe0f}", 2, "Mudlet 2: already wide, VS16 adds nothing");
}

#[test]
fn private_use_ignores_the_ambiguous_setting() {
    for glyph in ["\u{e000}", "\u{f8ff}", "\u{f0000}", "\u{10fffd}"] {
        both(glyph, 1, "Mudlet 1: widechar_private_use returns 1");
    }
    assert!(!ambiguous_cell('\u{e000}'));
}

#[test]
fn vs16_widens_a_base_with_an_emoji_form() {
    check("\u{2190}", false, 1, "Mudlet 1: ambiguous, setting off");
    check("\u{2190}", true, 2, "Mudlet 2: ambiguous, setting on");
    both("\u{2190}\u{fe0f}", 2, "Mudlet 2: base in 2000-2BFF plus VS16");
    both("\u{2620}\u{fe0f}", 2, "Mudlet 2: ConsoleWrap_spec skull and crossbones");
    check("\u{2620}", false, 1, "Mudlet 1: ConsoleWrap_spec, no VS16");
    check("e\u{301}\u{fe0f}", false, 1, "Mudlet 1: e has no emoji form");
}

#[test]
fn keycaps_need_the_enclosing_keycap() {
    both("#\u{fe0f}", 1, "Mudlet 1: # is outside hasEmojiForm, no U+20E3");
    both("#\u{fe0f}\u{20e3}", 2, "Mudlet 2: VS16 with U+20E3");
    both("1\u{fe0f}\u{20e3}", 2, "Mudlet 2: VS16 with U+20E3");
}

#[test]
fn only_the_base_code_point_is_measured() {
    both("\u{261d}\u{1f3fd}", 1, "Mudlet 1: base U+261D is narrow");
    both(
        "\u{915}\u{93e}",
        1,
        "Mudlet 1: base U+0915; the vowel sign adds nothing",
    );
    both("\u{1f1e8}", 1, "Mudlet 1: not in widechar's wide tables");
    both("\u{231a}\u{fe0e}", 2, "Mudlet 2: VS15 does not narrow the base");
    both("\u{1f44b}\u{1f3fe}", 2, "Mudlet 2: wide base");
    both("\u{1f469}\u{200d}\u{1f680}", 2, "Mudlet 2: wide base");
    both("\u{1f3fe}", 2, "Mudlet 2: a lone skin tone is wide");
}

#[test]
fn table_differences_from_unicode_width() {
    both("\u{903}", 0, "Mudlet 0: a lone spacing mark is combining");
    both("\u{3164}", 2, "Mudlet 2: Hangul filler is in the wide table");
    both("\u{fdd0}", 0, "Mudlet 0: noncharacter");
    both("\u{600}", 0, "Mudlet 0: format character is nonprint");
    both("\u{2d7f}", 0, "Mudlet 0: combining");
}

#[test]
fn a_flag_keeps_two_columns_unlike_mudlet() {
    let flag: Vec<u16> = "\u{1f1e8}\u{1f1e6}".encode_utf16().collect();
    assert!(!fits_unwrapped(&flag, 1), "drawn two cells wide");
    assert!(fits_unwrapped(&flag, 2));
}
