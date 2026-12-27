//! Scripted multiline text and label accessibility.
use super::*;

#[derive(Default)]
pub struct TextEdit {
    pub revision: u64,
    pub writer: u32,
    pub read_only: bool,
    pub tab_focus: bool,
    pub placeholder: String,
    pub font: String,
    pub size: i32,
}

impl TextEdit {
    pub(super) fn new() -> Self {
        let mut edit = Self::default();
        edit.invalidate();
        edit
    }

    // A queued browser edit must not undo a script write or survive a delete/recreate.
    fn invalidate(&mut self) {
        static SERIAL: AtomicU64 = AtomicU64::new(1);
        self.revision = SERIAL.fetch_add(1, Ordering::Relaxed);
        self.writer = 0;
    }
}

pub(super) fn edit(lua: &Lua, w: &mut Windows, a: &Args) -> Ret {
    let name = a.string(1, "text edit name")?;
    let Some(item) = w.widgets.items.get_mut(&name).filter(|v| v.kind == "textedit") else {
        let error = format!("text edit name '{name}' not found");
        return warn(lua, error);
    };
    let editor = item.text_edit.as_mut().expect("created with textedit");
    match a.func() {
        "getTextEditText" => return ret(lua, item.text.as_str()),
        "setTextEditText" | "clearTextEdit" => {
            item.text = if a.func() == "clearTextEdit" {
                String::new()
            } else {
                a.string(2, "text")?
            };
            editor.invalidate();
        }
        "setTextEditReadOnly" => {
            let value = a.boolean(2, "read only")?;
            if value != editor.read_only {
                editor.read_only = value;
                editor.invalidate();
            }
        }
        "setTextEditTabMovesFocus" => editor.tab_focus = a.boolean(2, "tab moves focus")?,
        "setTextEditPlaceholder" => editor.placeholder = a.string(2, "placeholder")?,
        "setTextEditStyleSheet" => item.style = a.string(2, "style sheet")?,
        "setTextEditFont" => {
            let font = a.string(2, "font")?;
            if font.contains('\0') {
                return warn(lua, "font name must not contain a NUL character");
            }
            editor.font = font;
        }
        "setTextEditFontSize" => {
            let size = a.int(2, "font size")?;
            if size <= 0 {
                return warn(lua, "size cannot be 0 or negative");
            }
            if size > 1000 {
                return warn(lua, format!("size {size} is too large, it cannot be more than 1000"));
            }
            editor.size = size;
        }
        _ => unreachable!(),
    }
    ret(lua, true)
}

impl Widget {
    pub fn label_role(&self, graphic: bool) -> &'static str {
        if !self.clickthrough
            && (self.accessible_role == "button"
                || (self.accessible_role.is_empty()
                    && (self.has_click_callback() || self.has_callback("setLabelReleaseCallback"))))
        {
            "button"
        } else if self.accessible_value.is_some() {
            "progressbar"
        } else if graphic {
            "graphic"
        } else {
            "text"
        }
    }
}

// TLabelModel::effectiveAccessibleName prefers explicit names, then
// displayed text, then the tooltip. Handle well-formed inline markup and
// common HTML spacing without interpreting a style sheet or loading images.
fn plain_name(text: &str) -> String {
    let simplify = |s: &str| {
        s.replace('\u{fffc}', "")
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
    };
    if !text.contains(['<', '&']) {
        return simplify(text);
    }
    let fragment = format!(
        "<label>{}</label>",
        text.replace("&nbsp;", " ").replace("<br>", "<br/>")
    );
    if !mud_core::xml_cost::affordable(&fragment) {
        return simplify(text);
    }
    let Ok(doc) = roxmltree::Document::parse(&fragment) else {
        return simplify(text);
    };
    let mut plain = String::new();
    for node in doc.descendants() {
        if node.is_text() {
            plain.push_str(node.text().unwrap_or_default());
        } else if node.has_tag_name("br") {
            plain.push(' ');
        }
    }
    simplify(&plain)
}

pub(super) fn label(lua: &Lua, w: &mut Windows, a: &Args) -> Ret {
    let name = a.string(1, "label name")?;
    let label = w.widgets.items.get_mut(&name).filter(|v| v.kind == "label");
    if a.func() == "getLabelText" {
        return match label {
            Some(item) => {
                if let Some(label) = w.labels.get(&name).filter(|l| l.link_style.is_some()) {
                    ret(lua, label.read_text(&item.text))
                } else {
                    ret(lua, item.text.as_str())
                }
            }
            None => warn(lua, format!("label \"{name}\" not found")),
        };
    }
    if name.is_empty() {
        return warn(lua, "a label cannot have an empty string as its name");
    }
    let Some(item) = label else {
        return warn(lua, format!("label name '{name}' not found"));
    };
    match a.func() {
        "getLabelToolTip" => return ret(lua, item.tooltip.as_str()),
        "setLabelToolTip" => {
            let text = a.string(2, "text")?;
            if a.len() > 2 {
                a.number(3, "duration")?;
            }
            item.tooltip = text;
        }
        "resetLabelToolTip" => item.tooltip.clear(),
        "getLabelAccessibleName" => {
            if !item.accessible_name.is_empty() {
                return ret(lua, item.accessible_name.as_str());
            }
            let text = plain_name(&item.text);
            if !text.is_empty() {
                return ret(lua, text);
            }
            if item.tooltip.contains('<') {
                return ret(lua, plain_name(&item.tooltip));
            }
            return ret(lua, item.tooltip.split_whitespace().collect::<Vec<_>>().join(" "));
        }
        "setLabelAccessibleName" => item.accessible_name = a.string(2, "name")?,
        "getLabelAccessibleRole" => {
            return ret(
                lua,
                item.label_role(w.labels.get(&name).is_some_and(|l| l.image.is_some())),
            )
        }
        "setLabelAccessibleRole" => {
            let role = a.string(2, "role")?;
            if !matches!(role.as_str(), "" | "button" | "text") {
                return warn(
                    lua,
                    format!(
                        "'{role}' is not a valid role - use 'button', 'text', or '' to decide by the label's callbacks"
                    ),
                );
            }
            item.accessible_role = role;
        }
        "getLabelLiveRegion" => {
            return ret(
                lua,
                if item.live_region.is_empty() {
                    "off"
                } else {
                    item.live_region.as_str()
                },
            )
        }
        "setLabelLiveRegion" => {
            let mode = a.string(2, "live region")?;
            if !matches!(mode.as_str(), "polite" | "assertive" | "off") {
                return warn(
                    lua,
                    format!("'{mode}' is not a valid live region - use 'polite', 'assertive' or 'off'"),
                );
            }
            item.live_region = mode;
        }
        "setLabelAccessibleValue" => {
            let value = a.number(2, "value")?;
            let min = if a.is_none_or_nil(3) {
                0.0
            } else {
                a.number(3, "minimum")?
            };
            let max = if a.is_none_or_nil(4) {
                100.0
            } else {
                a.number(4, "maximum")?
            };
            if !value.is_finite() || !min.is_finite() || !max.is_finite() {
                return warn(lua, "the value, minimum and maximum must be finite numbers");
            }
            if min >= max {
                return warn(
                    lua,
                    format!("the minimum ({min}) must be less than the maximum ({max})"),
                );
            }
            item.accessible_value = Some((value.clamp(min, max), min, max));
        }
        "getLabelAccessibleValue" => {
            return match item.accessible_value {
                Some(value) => ret(lua, value),
                None => ret(lua, Value::Nil),
            }
        }
        "clearLabelAccessibleValue" => item.accessible_value = None,
        _ => unreachable!(),
    }
    ret(lua, true)
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_label_that_takes_the_parser_minutes_is_still_named() {
        assert_eq!(super::plain_name("<b>Go</b> north"), "Go north");
        let names: String = (0..20_000).map(|i| format!(" xmlns:a{i}='u'")).collect();
        let text = format!("<b{names}>{}Go</b>", "<a xmlns='u'/>".repeat(20_000));
        let started = std::time::Instant::now();
        super::plain_name(&text);
        assert!(started.elapsed().as_secs() < 5, "{:?}", started.elapsed());
    }
}
