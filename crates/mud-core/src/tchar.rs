// Ported from Mudlet src/TBuffer.h (class TChar) at e78d575.
// Copyright (C) 2008-2013 by Heiko Koehn, 2014-2025 by Stephen Lyons and
// other Mudlet authors. GPL-2.0-or-later upstream; this port GPL-3.0-or-later.

use bitflags::bitflags;

bitflags! {
    /// Per-character attributes. Values match Mudlet's `TChar::AttributeFlag`
    /// so that Lua-visible numbers stay the same.
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
    pub struct Attr: u32 {
        const BOLD = 0x1;
        const ITALIC = 0x2;
        const UNDERLINE = 0x4;
        const OVERLINE = 0x8;
        const STRIKEOUT = 0x10;
        const REVERSE = 0x20;
        const BLINK = 0x40;
        const FAST_BLINK = 0x80;
        const ALT_FONT_1 = 0x100;
        const ALT_FONT_2 = 0x200;
        const ALT_FONT_3 = 0x400;
        const ALT_FONT_4 = 0x800;
        const ALT_FONT_5 = 0x1000;
        const ALT_FONT_6 = 0x2000;
        const ALT_FONT_7 = 0x4000;
        const ALT_FONT_8 = 0x8000;
        const ALT_FONT_9 = 0x10000;
        const CONCEALED = 0x20000;
        /// Marks a search hit.
        const FOUND = 0x100000;
        /// Text the client echoed, not the game.
        const ECHO = 0x200000;
        const UNDERLINE_WAVY = 0x400000;
        const UNDERLINE_DOTTED = 0x800000;
        const UNDERLINE_DASHED = 0x1000000;
        const SELECTED = 0x2000000;
        /// The game asked for bold (SGR 1) even where it shows as a bright colour.
        const BOLD_ASKED = 0x4000000;
        const SILENCED = 0x8000000;

        const BLINK_MASK = 0xC0;
        const ALT_FONT_MASK = 0x1ff00;
        /// The attributes that change how a character is drawn.
        const TEST_MASK = 0x1c3ffff;
    }
}

impl Attr {
    /// The flag for SGR alternate font `n` (1..=9); empty for 0 or out of range.
    pub fn alt_font(n: u8) -> Attr {
        if (1..=9).contains(&n) {
            Attr::from_bits_retain(0x80 << n)
        } else {
            Attr::empty()
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Color {
    pub r: u8,
    pub g: u8,
    pub b: u8,
    pub a: u8,
}

impl Color {
    pub const BLACK: Color = Color::rgb(0, 0, 0);
    pub const LIGHT_GRAY: Color = Color::rgb(192, 192, 192);
    pub const TRANSPARENT: Color = Color { r: 0, g: 0, b: 0, a: 0 };

    pub const fn rgb(r: u8, g: u8, b: u8) -> Color {
        Color { r, g, b, a: 255 }
    }

    /// `QColor::name()`: `#rrggbb`, the alpha left out.
    pub fn hex_rgb(self) -> String {
        format!("#{:02x}{:02x}{:02x}", self.r, self.g, self.b)
    }

    /// `QColor::name(QColor::HexArgb)`: `#aarrggbb`.
    pub fn hex_argb(self) -> String {
        format!("#{:02x}{:02x}{:02x}{:02x}", self.a, self.r, self.g, self.b)
    }

    /// The `#` forms `QColor` reads from a string: `#rgb`, `#rrggbb`,
    /// `#aarrggbb`, `#rrrgggbbb` and `#rrrrggggbbbb`. Colour names ("red")
    /// are not known here.
    pub fn from_hex(text: &str) -> Option<Color> {
        let digits = text.strip_prefix('#')?;
        if !digits.bytes().all(|b| b.is_ascii_hexdigit()) {
            return None;
        }
        // The leading two digits of a channel, as Qt keeps of the long forms.
        let channel = |start: usize, width: usize| {
            let v = u8::from_str_radix(&digits[start..start + width.min(2)], 16).unwrap_or(0);
            if width == 1 {
                v * 17
            } else {
                v
            }
        };
        match digits.len() {
            8 => Some(Color {
                a: channel(0, 2),
                r: channel(2, 2),
                g: channel(4, 2),
                b: channel(6, 2),
            }),
            3 | 6 | 9 | 12 => {
                let w = digits.len() / 3;
                Some(Color::rgb(channel(0, w), channel(w, w), channel(2 * w, w)))
            }
            _ => None,
        }
    }
}

/// The format of one UTF-16 code unit of line text.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TChar {
    /// Explicit colours can coincide with the profile defaults.
    pub explicit_fg: bool,
    pub explicit_bg: bool,
    pub fg: Color,
    pub bg: Color,
    pub flags: Attr,
    /// 0 = no link, else an id in the buffer's `LinkStore`.
    pub link_index: u16,
    /// Display-only OSC 8 hint. Never use as an executable LinkStore index.
    pub uri_hint: u32,
    /// Identifier for an inert, server-suggested command. Never a Lua link.
    pub mxp_send: u32,
}

impl TChar {
    pub const fn new(fg: Color, bg: Color, flags: Attr, link_index: u16) -> TChar {
        TChar {
            explicit_fg: false,
            explicit_bg: false,
            fg,
            bg,
            flags,
            link_index,
            uri_hint: 0,
            mxp_send: 0,
        }
    }

    /// A copy for use in another buffer: the selection does not travel.
    pub fn copied(&self) -> TChar {
        TChar {
            flags: self.flags - Attr::SELECTED,
            uri_hint: 0,
            mxp_send: 0,
            ..*self
        }
    }
}

impl Default for TChar {
    fn default() -> TChar {
        TChar::new(Color::LIGHT_GRAY, Color::BLACK, Attr::empty(), 0)
    }
}

/// The 16 ANSI colours: 0..8 normal, 8..16 light. Defaults are Mudlet's
/// (`TBuffer::resetColors`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Palette {
    pub ansi: [Color; 16],
    pub fg: Color,
    pub bg: Color,
}

impl Palette {
    /// The profile's sixteen ANSI colours followed by xterm's fixed cube and greys.
    pub fn indexed(&self, index: u8) -> Color {
        self.ansi
            .get(index as usize)
            .copied()
            .unwrap_or_else(|| crate::sgr::color_256(index as usize))
    }
}

impl Default for Palette {
    fn default() -> Palette {
        Palette {
            ansi: [
                Color::rgb(0, 0, 0),
                Color::rgb(128, 0, 0),
                Color::rgb(0, 128, 0),
                Color::rgb(128, 128, 0),
                Color::rgb(0, 0, 128),
                Color::rgb(128, 0, 128),
                Color::rgb(0, 128, 128),
                Color::rgb(192, 192, 192),
                Color::rgb(128, 128, 128),
                Color::rgb(255, 0, 0),
                Color::rgb(0, 255, 0),
                Color::rgb(255, 255, 0),
                Color::rgb(0, 0, 255),
                Color::rgb(255, 0, 255),
                Color::rgb(0, 255, 255),
                Color::rgb(255, 255, 255),
            ],
            fg: Color::LIGHT_GRAY,
            bg: Color::BLACK,
        }
    }
}
