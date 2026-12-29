// Ported from Mudlet src/TBuffer.cpp (decodeSGR, decodeSGR38, decodeSGR48,
// computeCurrentAttributeFlags) at e78d575.
// Copyright (C) 2008-2013 by Heiko Koehn, 2014-2025 by Stephen Lyons and
// other Mudlet authors. GPL-2.0-or-later upstream; this port GPL-3.0-or-later.

use crate::tchar::{Attr, Color, Palette, TChar};

/// The "pen" that SGR sequences change and incoming text is written with.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SgrState {
    // Keep provenance separate from is_default_color, which controls bold
    // rendering and can change even on an indexed background operation.
    pub explicit_fg: bool,
    pub explicit_bg: bool,
    pub fg: Color,
    /// What `fg` becomes when bold is shown as a bright colour.
    pub fg_light: Color,
    pub bg: Color,
    /// True while the foreground is the profile default: bold then shows as a
    /// bold font, otherwise as the light colour.
    pub is_default_color: bool,
    pub bold: bool,
    pub bold_asked: bool,
    pub italic: bool,
    pub overline: bool,
    pub reverse: bool,
    pub strikeout: bool,
    pub underline: bool,
    pub underline_wavy: bool,
    pub underline_dotted: bool,
    pub underline_dashed: bool,
    pub blink: bool,
    pub fast_blink: bool,
    pub concealed: bool,
    pub alt_font: u8,
}

impl SgrState {
    pub fn new(palette: &Palette) -> SgrState {
        SgrState {
            explicit_fg: false,
            explicit_bg: false,
            fg: palette.fg,
            fg_light: palette.fg,
            bg: palette.bg,
            is_default_color: true,
            bold: false,
            bold_asked: false,
            italic: false,
            overline: false,
            reverse: false,
            strikeout: false,
            underline: false,
            underline_wavy: false,
            underline_dotted: false,
            underline_dashed: false,
            blink: false,
            fast_blink: false,
            concealed: false,
            alt_font: 0,
        }
    }

    pub fn flags(&self) -> Attr {
        let mut f = Attr::empty();
        f.set(Attr::BOLD, self.is_default_color && self.bold);
        f.set(Attr::ITALIC, self.italic);
        f.set(Attr::OVERLINE, self.overline);
        f.set(Attr::REVERSE, self.reverse);
        f.set(Attr::STRIKEOUT, self.strikeout);
        f.set(Attr::UNDERLINE, self.underline);
        f.set(Attr::UNDERLINE_WAVY, self.underline_wavy);
        f.set(Attr::UNDERLINE_DOTTED, self.underline_dotted);
        f.set(Attr::UNDERLINE_DASHED, self.underline_dashed);
        if self.fast_blink {
            f |= Attr::FAST_BLINK;
        } else if self.blink {
            f |= Attr::BLINK;
        }
        f |= Attr::alt_font(self.alt_font);
        f.set(Attr::CONCEALED, self.concealed);
        f.set(Attr::BOLD_ASKED, self.bold_asked);
        f
    }

    /// The format a character arriving now gets.
    pub fn tchar(&self) -> TChar {
        let fg = if !self.is_default_color && self.bold {
            self.fg_light
        } else {
            self.fg
        };
        TChar {
            explicit_fg: self.explicit_fg,
            explicit_bg: self.explicit_bg,
            ..TChar::new(fg, self.bg, self.flags(), 0)
        }
    }

    fn clear_underline(&mut self) {
        self.underline = false;
        self.underline_wavy = false;
        self.underline_dotted = false;
        self.underline_dashed = false;
    }

    /// Applies the parameter string of a `CSI ... m` sequence.
    pub fn decode(&mut self, sequence: &str, palette: &Palette) {
        // Nearly every sequence is short: only a long one needs memory of its own.
        let mut few = [""; 8];
        let mut many = Vec::new();
        let total = sequence.split(';').count();
        let params: &[&str] = if total <= few.len() {
            few.iter_mut()
                .zip(sequence.split(';'))
                .for_each(|(to, param)| *to = param);
            &few[..total]
        } else {
            many.extend(sequence.split(';'));
            &many
        };
        let mut i = 0;
        while i < total {
            let param = params[i];
            if param.contains(':') {
                self.decode_colon(param, palette);
                i += 1;
                continue;
            }
            let tag: u32 = if param.is_empty() {
                0
            } else {
                match param.parse() {
                    Ok(n) => n,
                    Err(_) => {
                        i += 1;
                        continue;
                    }
                }
            };
            match tag {
                0 => *self = SgrState::new(palette),
                1 => {
                    self.bold = true;
                    self.bold_asked = true;
                }
                2 | 22 => {
                    self.bold = false;
                    self.bold_asked = false;
                }
                3 => self.italic = true,
                4 => {
                    self.clear_underline();
                    self.underline = true;
                }
                5 => {
                    self.blink = true;
                    self.fast_blink = false;
                }
                6 => {
                    self.blink = false;
                    self.fast_blink = true;
                }
                7 => self.reverse = true,
                8 => self.concealed = true,
                9 => self.strikeout = true,
                10..=19 => self.alt_font = (tag - 10) as u8,
                23 => self.italic = false,
                24 => self.clear_underline(),
                25 => {
                    self.blink = false;
                    self.fast_blink = false;
                }
                27 => self.reverse = false,
                28 => self.concealed = false,
                29 => self.strikeout = false,
                30..=37 => {
                    self.explicit_fg = true;
                    let n = (tag - 30) as usize;
                    self.fg = palette.ansi[n];
                    self.fg_light = palette.ansi[n + 8];
                    self.is_default_color = false;
                }
                38 | 48 => {
                    // The semicolon form: the arguments are the parameters
                    // that follow. Gather them so both forms share a decoder.
                    if i + 1 >= total {
                        return;
                    }
                    let rest = &params[i + 1..];
                    let mut args = [param, "", "", "", "", ""];
                    let (given, consumed) = match rest[0] {
                        "5" => {
                            let n = rest.len().min(2);
                            args[1..=n].copy_from_slice(&rest[..n]);
                            (1 + n, 2)
                        }
                        "2" => {
                            // No colour space id in this form: leave its slot empty.
                            args[1] = "2";
                            let n = rest.len().min(4) - 1;
                            args[3..3 + n].copy_from_slice(&rest[1..=n]);
                            (3 + n, 4)
                        }
                        "4" => (1, 5),
                        "3" => (1, 4),
                        _ => (1, 1),
                    };
                    if given > 1 {
                        if tag == 38 {
                            self.decode_38(&args[..given], palette);
                        } else {
                            self.decode_48(&args[..given], palette);
                        }
                    }
                    i += consumed;
                }
                39 => {
                    self.explicit_fg = false;
                    self.fg = palette.fg;
                    self.fg_light = palette.fg;
                    self.is_default_color = true;
                }
                40..=47 => {
                    self.explicit_bg = true;
                    self.bg = palette.ansi[(tag - 40) as usize];
                }
                49 => {
                    self.explicit_bg = false;
                    self.bg = palette.bg;
                }
                53 => self.overline = true,
                55 => self.overline = false,
                58 => {
                    // Underline colour is not supported; skip its arguments.
                    i += match params.get(i + 1).copied() {
                        Some("5") => 2,
                        Some("2") | Some("3") => 4,
                        Some("4") => 5,
                        Some(_) => 1,
                        None => 0,
                    };
                }
                90..=97 => {
                    self.explicit_fg = true;
                    let c = palette.ansi[(tag - 90) as usize + 8];
                    self.fg = c;
                    self.fg_light = c;
                    self.is_default_color = false;
                }
                100..=107 => {
                    self.explicit_bg = true;
                    self.bg = palette.ansi[(tag - 100) as usize + 8];
                }
                _ => {}
            }
            i += 1;
        }
    }

    /// One parameter with colon-separated sub-parameters (ITU T.416 form).
    fn decode_colon(&mut self, param: &str, palette: &Palette) {
        let parts: Vec<&str> = param.split(':').collect();
        match parts[0] {
            "38" if parts.len() >= 2 => self.decode_38(&parts, palette),
            "48" if parts.len() >= 2 => self.decode_48(&parts, palette),
            "4" => {
                self.clear_underline();
                match parts.get(1).copied() {
                    Some("1") | Some("2") => self.underline = true,
                    Some("3") => {
                        self.underline = true;
                        self.underline_wavy = true;
                    }
                    Some("4") => {
                        self.underline = true;
                        self.underline_dotted = true;
                    }
                    Some("5") => {
                        self.underline = true;
                        self.underline_dashed = true;
                    }
                    _ => {}
                }
            }
            "3" => self.italic = matches!(parts.get(1).copied(), Some("1") | Some("2")),
            _ => {}
        }
    }

    /// `parts` = ["38", type, ...]: type 5 = [.., index], type 2 =
    /// [.., colour space id, r, g, b].
    fn decode_38(&mut self, parts: &[&str], palette: &Palette) {
        match parts[1] {
            "5" => {
                let Some(tag) = index_256(parts.get(2).copied()) else {
                    return;
                };
                self.explicit_fg = true;
                if tag < 16 {
                    self.bold = tag >= 8;
                    self.is_default_color = false;
                    self.fg = palette.ansi[tag % 8];
                    self.fg_light = palette.ansi[tag % 8 + 8];
                } else {
                    self.fg = color_256(tag);
                    self.fg_light = self.fg;
                }
            }
            "2" => {
                self.explicit_fg = true;
                self.fg = rgb_from(parts);
                self.fg_light = self.fg;
            }
            _ => {}
        }
    }

    fn decode_48(&mut self, parts: &[&str], palette: &Palette) {
        match parts[1] {
            "5" => {
                let Some(tag) = index_256(parts.get(2).copied()) else {
                    return;
                };
                self.explicit_bg = true;
                if tag < 16 {
                    // Upstream clears this here too, although only the
                    // background changes.
                    self.is_default_color = false;
                    self.bg = palette.ansi[tag];
                } else {
                    self.bg = color_256(tag);
                }
            }
            "2" => {
                self.explicit_bg = true;
                self.bg = rgb_from(parts);
            }
            _ => {}
        }
    }
}

/// A missing index is 0; one that is not a number in 0..=255 is refused.
fn index_256(s: Option<&str>) -> Option<usize> {
    match s {
        None | Some("") => Some(0),
        Some(s) => s.parse::<usize>().ok().filter(|n| *n < 256),
    }
}

/// Colours 16..=255 of the xterm 256 colour table.
pub(crate) fn color_256(tag: usize) -> Color {
    if tag < 232 {
        let t = tag - 16;
        let (r, g, b) = (t / 36, (t % 36) / 6, t % 6);
        let level = |v: usize| if v == 0 { 0 } else { ((v - 1) * 40 + 95) as u8 };
        Color::rgb(level(r), level(g), level(b))
    } else {
        let v = ((tag - 232) * 10 + 8) as u8;
        Color::rgb(v, v, v)
    }
}

fn rgb_from(parts: &[&str]) -> Color {
    if parts.len() < 4 {
        return Color::BLACK;
    }
    let component = |i: usize| -> u8 {
        parts
            .get(i)
            .and_then(|s| s.parse::<i64>().ok())
            .map(|n| n.clamp(0, 255) as u8)
            .unwrap_or(0)
    };
    Color::rgb(component(3), component(4), component(5))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn decode(seq: &str) -> SgrState {
        let p = Palette::default();
        let mut s = SgrState::new(&p);
        s.decode(seq, &p);
        s
    }

    #[test]
    fn basic_colours_and_bold() {
        let s = decode("1;31");
        assert!(s.bold && s.bold_asked && !s.is_default_color);
        assert_eq!(s.fg, Color::rgb(128, 0, 0));
        // Bold on a coloured foreground shows as the light colour, not a bold font.
        assert_eq!(s.tchar().fg, Color::rgb(255, 0, 0));
        assert_eq!(s.tchar().flags, Attr::BOLD_ASKED);
        // On the default colour it is a bold font.
        assert_eq!(decode("1").tchar().flags, Attr::BOLD | Attr::BOLD_ASKED);
    }

    #[test]
    fn reset_and_empty_parameter() {
        let p = Palette::default();
        let mut s = SgrState::new(&p);
        s.decode("1;4;31;42", &p);
        s.decode("", &p);
        assert_eq!(s, SgrState::new(&p));
    }

    #[test]
    fn colour_256_and_rgb_both_forms() {
        assert_eq!(decode("38;5;196").fg, Color::rgb(255, 0, 0));
        assert_eq!(decode("38:5:196").fg, Color::rgb(255, 0, 0));
        assert_eq!(decode("38;5;244").fg, Color::rgb(128, 128, 128));
        assert_eq!(decode("38;2;1;2;3").fg, Color::rgb(1, 2, 3));
        assert_eq!(decode("38:2::1:2:3").fg, Color::rgb(1, 2, 3));
        assert_eq!(decode("48;2;10;20;300").bg, Color::rgb(10, 20, 255));
        assert_eq!(decode("48;5;9").bg, Color::rgb(255, 0, 0));
        // 38;5;n below 16 sets bold from the bright half.
        let s = decode("38;5;12");
        assert!(s.bold);
        assert_eq!(s.tchar().fg, Color::rgb(0, 0, 255));
    }

    #[test]
    fn parameters_after_extended_colour_still_apply() {
        let s = decode("38;5;196;4;48;2;1;2;3;9");
        assert!(s.underline && s.strikeout);
        assert_eq!(s.bg, Color::rgb(1, 2, 3));
        // An out of range index leaves the colour alone.
        assert_eq!(decode("38;5;999").fg, Color::LIGHT_GRAY);
    }

    #[test]
    fn underline_styles_and_blink() {
        let s = decode("4:3");
        assert!(s.underline && s.underline_wavy);
        assert_eq!(s.flags(), Attr::UNDERLINE | Attr::UNDERLINE_WAVY);
        assert!(!decode("4:3;4:0").underline);
        assert!(!decode("4:3;4").underline_wavy);
        assert_eq!(decode("5;6").flags(), Attr::FAST_BLINK);
        assert_eq!(decode("6;5").flags(), Attr::BLINK);
        assert_eq!(decode("11").flags(), Attr::ALT_FONT_1);
        assert_eq!(decode("19").flags(), Attr::ALT_FONT_9);
    }

    #[test]
    fn bright_and_default_colours() {
        let s = decode("91;101");
        assert_eq!(s.fg, Color::rgb(255, 0, 0));
        assert_eq!(s.bg, Color::rgb(255, 0, 0));
        let s = decode("31;39;49");
        assert!(s.is_default_color);
        assert_eq!(s.fg, Color::LIGHT_GRAY);
        // Underline colour arguments are skipped, not read as SGR codes.
        assert!(!decode("58;5;1").bold);
        assert!(!decode("58;2;1;1;1").bold);
    }
}
