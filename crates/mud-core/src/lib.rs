//! Core of the MUD client: no UI, no Lua. A port of parts of Mudlet
//! (<https://www.mudlet.org>); see PORTING.md for what comes from where.

pub mod automation;
pub mod buffer;
pub mod console;
pub mod encoding;
pub mod html;
pub mod link_style;
pub mod map;
pub mod mxp;
pub mod mxp_send;
pub mod parser;
pub mod sgr;
pub mod tchar;
pub mod wrap;
pub mod xml_cost;

pub use buffer::{BlankLineBehaviour, BufferEvent, Line, Link, LinkStore, Point, TBuffer};
pub use console::Console;
pub use parser::TextDecoder;
pub use sgr::SgrState;
pub use tchar::{Attr, Color, Palette, TChar};
pub use wrap::WrapInfo;

/// Control characters, and those that hide text or change its direction.
pub fn hidden(c: char) -> bool {
    c.is_control()
        || matches!(c, '\u{ad}' | '\u{34f}' | '\u{61c}' | '\u{115f}'..='\u{1160}' | '\u{17b4}'..='\u{17b5}'
            | '\u{180b}'..='\u{180f}' | '\u{200b}'..='\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2060}'..='\u{206f}'
            | '\u{3164}' | '\u{feff}' | '\u{ffa0}' | '\u{fff9}'..='\u{fffb}' | '\u{e0000}'..='\u{e007f}')
}

/// A path as scripts see it. Like Mudlet's, it has forward slashes on Windows
/// too: scripts append "/name" to these and match them against each other.
pub fn script_path(path: &std::path::Path) -> String {
    let path = path.to_string_lossy();
    if !cfg!(windows) {
        return path.into_owned();
    }
    // Windows reads `\\?\` paths literally, so those keep their backslashes
    // unless a plain drive path says the same.
    match path.strip_prefix(r"\\?\") {
        Some(plain) if plain.as_bytes().get(1) == Some(&b':') => plain.replace('\\', "/"),
        Some(_) => path.into_owned(),
        None => path.replace('\\', "/"),
    }
}

#[cfg(all(test, windows))]
mod tests {
    #[test]
    fn script_paths_use_forward_slashes() {
        for (given, want) in [
            (r"E:\Mist\profiles/Demo", "E:/Mist/profiles/Demo"),
            (r"\\?\E:\Mist", "E:/Mist"),
            (r"\\nas\share\a", "//nas/share/a"),
            (r"\\?\UNC\nas\share", r"\\?\UNC\nas\share"),
            ("", ""),
        ] {
            assert_eq!(super::script_path(given.as_ref()), want);
        }
    }
}
