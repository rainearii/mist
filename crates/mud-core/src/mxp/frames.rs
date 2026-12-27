//! Data-only FRAME and DEST tags. The host owns the actual windows and
//! decides whether to consume a tag or leave its original text on screen.
use crate::mxp_send::{printable, value};
use std::collections::BTreeMap;

pub const MAX_FRAMES: usize = 20;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Request {
    Open(Frame),
    Focus(String),
    Close(String),
    Destination {
        name: String,
        eof: bool,
        eol: bool,
    },
    End,
    Line {
        name: String,
        text: Vec<u16>,
        cells: Vec<crate::TChar>,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Frame {
    pub parent: Option<String>,
    pub header: bool,
    pub name: String,
    pub title: String,
    pub align: String,
    pub dock: Option<String>,
    pub width: String,
    pub height: String,
    pub left: Option<String>,
    pub top: Option<String>,
    pub external: bool,
    pub scrolling: bool,
}

// Mxp::push bounds the entire raw tag to 1024 UTF-16 units before
// parsing. Names and attributes are all slices of that bounded token.
fn name_valid(name: &str) -> bool {
    !name.is_empty()
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
}

pub(super) fn parse(raw: &str) -> Option<Request> {
    if raw.eq_ignore_ascii_case("/dest") {
        return Some(Request::End);
    }
    let (tag, mut rest) = raw.trim_end_matches('/').split_once(char::is_whitespace)?;
    let mut fields = BTreeMap::new();
    let mut positional = None;
    while !rest.trim_start().is_empty() {
        rest = rest.trim_start();
        let end = rest.find(['=', ' ', '\t', '\'', '"']).unwrap_or(rest.len());
        let key = rest[..end].to_ascii_lowercase();
        let tail = rest[end..].trim_start();
        if let Some(body) = tail.strip_prefix('=') {
            let (arg, next) = value(body.trim_start())?;
            if key.is_empty() || !printable(arg) || fields.insert(key, arg).is_some() {
                return None;
            }
            rest = next;
        } else if matches!(key.as_str(), "internal" | "external" | "floating" | "eof" | "eol") {
            fields.insert(key, "");
            rest = tail;
        } else {
            let (arg, next) = value(rest)?;
            if positional.replace(arg).is_some() {
                return None;
            }
            rest = next;
        }
    }
    let name = fields.get("name").copied().or(positional)?;
    if !name_valid(name) {
        return None;
    }
    let flag = |key: &str| fields.contains_key(key);
    if tag.eq_ignore_ascii_case("dest") {
        return Some(Request::Destination {
            name: name.to_owned(),
            eof: flag("eof"),
            eol: flag("eol"),
        });
    }
    if !tag.eq_ignore_ascii_case("frame") {
        return None;
    }
    let attr = |key: &str| fields.get(key).map(|v| (*v).to_owned());
    match attr("action").unwrap_or_default().to_ascii_lowercase().as_str() {
        "close" => Some(Request::Close(name.to_owned())),
        "focus" => Some(Request::Focus(name.to_owned())),
        _ => Some(Request::Open(Frame {
            name: name.to_owned(),
            title: attr("title").unwrap_or_else(|| name.to_owned()),
            align: attr("align").unwrap_or_else(|| "left".into()).to_ascii_lowercase(),
            dock: attr("dock"),
            width: attr("width").unwrap_or_else(|| "25%".into()),
            height: attr("height").unwrap_or_else(|| "25%".into()),
            left: attr("left"),
            top: attr("top"),
            parent: None,
            header: flag("title") && !flag("floating"),
            external: flag("external") && !flag("internal"),
            scrolling: fields.get("scrolling").is_none_or(|s| s.eq_ignore_ascii_case("yes")),
        })),
    }
}

pub type Handler<'a> = dyn FnMut(Request) -> bool + 'a;

pub(crate) struct Destination {
    name: String,
    text: Vec<u16>,
    cells: Vec<crate::TChar>,
    sgr: Option<crate::SgrState>,
}

#[derive(Default)]
pub(crate) struct Route<'a> {
    pub handler: Option<&'a mut Handler<'a>>,
    pub destination: Option<Destination>,
}

impl Route<'_> {
    // Inside parse_chunk the decoder writes to the destination. Outside it,
    // leave the main prompt available to ordinary terminal and local output.
    pub fn swap(
        &mut self,
        text: &mut Vec<u16>,
        cells: &mut Vec<crate::TChar>,
        sgr: &mut crate::SgrState,
        palette: &crate::Palette,
    ) {
        if let Some(d) = &mut self.destination {
            std::mem::swap(text, &mut d.text);
            std::mem::swap(cells, &mut d.cells);
            std::mem::swap(sgr, d.sgr.get_or_insert_with(|| crate::SgrState::new(palette)));
        }
    }

    pub fn line(&mut self, text: &mut Vec<u16>, cells: &mut Vec<crate::TChar>) -> bool {
        let Some(d) = &self.destination else {
            return false;
        };
        // Links and SEND indices belong to the main console.
        for cell in cells.iter_mut() {
            cell.uri_hint = 0;
            cell.link_index = 0;
        }
        let event = Request::Line {
            name: d.name.clone(),
            text: std::mem::take(text),
            cells: std::mem::take(cells),
        };
        if let Some(handler) = &mut self.handler {
            handler(event);
        }
        true
    }

    pub fn tag(&mut self, raw: &str, text: &mut Vec<u16>, cells: &mut Vec<crate::TChar>) -> Option<bool> {
        let mut request = parse(raw)?;
        if let Request::Open(frame) = &mut request {
            if !frame.external {
                frame.parent = self.destination.as_ref().map(|d| d.name.clone());
            }
        }
        let handler = self.handler.as_mut()?;
        match request {
            Request::Destination { ref name, .. } => {
                if self.destination.is_some() {
                    return None;
                }
                let name = name.clone();
                if handler(request) {
                    self.destination = Some(Destination {
                        name,
                        text: std::mem::take(text),
                        cells: std::mem::take(cells),
                        sgr: None,
                    });
                }
            }
            Request::End => {
                if !text.is_empty() {
                    self.line(text, cells);
                }
                if let Some(d) = self.destination.take() {
                    *text = d.text;
                    *cells = d.cells;
                }
            }
            other => {
                if !handler(other) {
                    return None;
                }
            }
        }
        Some(false)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn mixed_case_and_quoted_values_keep_the_name_and_title() {
        let Some(Request::Open(f)) =
            parse(r#"FrAmE Name='Map_1-A' TITLE="look > here" WIDTH=20c External Scrolling=no"#)
        else {
            panic!()
        };
        assert_eq!(f.name, "Map_1-A");
        assert_eq!(f.title, "look > here");
        assert!(f.external && !f.scrolling);
        assert_eq!(f.width, "20c");
        assert_eq!(
            parse("dest Map_1-A EOF"),
            Some(Request::Destination {
                name: f.name,
                eof: true,
                eol: false
            })
        );
        assert_eq!(parse("/Dest"), Some(Request::End));
    }

    #[test]
    fn plain_names_only_with_no_additional_name_limit() {
        for bad in [
            "frame name='space here'",
            "FRAME x.y",
            "DEST ../x",
            "FRAME name=",
            "FRAME =value",
            "FRAME foo name=bar name=x",
        ] {
            assert!(parse(bad).is_none(), "{bad}");
        }
        let name = "x".repeat(80);
        assert_eq!(parse(&format!("FRAME {name} ACTION=close")), Some(Request::Close(name)));
    }
}
