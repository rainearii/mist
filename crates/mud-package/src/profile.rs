// Follows Mudlet src/XMLexport.cpp at e78d575.
// Copyright (C) 2008-2013 by Heiko Koehn, 2014 by Ahmed Charles, 2016-2017 by
// Ian Adkins, 2017-2026 by Stephen Lyons, 2025 by Lecker Kebap.
// GPL-2.0-or-later upstream; this port GPL-3.0-or-later.

//! Ordered Mudlet 1.001 profile serialization. The runtime package reader
//! flattens groups and omits disabled items, so keep the export tree separate.
use super::invalid;
use std::{
    collections::{BTreeMap, BTreeSet},
    io,
};

/// The automation sections of a Mudlet file.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Kind {
    Trigger,
    Timer,
    Alias,
    Action,
    Script,
    Key,
}

impl Kind {
    const ALL: [Self; 6] = [
        Self::Trigger,
        Self::Timer,
        Self::Alias,
        Self::Action,
        Self::Script,
        Self::Key,
    ];
    fn tag(self) -> &'static str {
        match self {
            Self::Trigger => "Trigger",
            Self::Timer => "Timer",
            Self::Alias => "Alias",
            Self::Action => "Action",
            Self::Script => "Script",
            Self::Key => "Key",
        }
    }
    fn flags(self) -> &'static str {
        match self{
Self::Trigger=>"isTempTrigger isMultiline isPerlSlashGOption isColorizerTrigger isFilterTrigger isSoundTrigger isColorTrigger isColorTriggerFg isColorTriggerBg",
Self::Timer=>"isTempTimer isOffsetTimer",
Self::Action=>"isPushButton isFlatButton useCustomLayout",
_=>""
}
    }
    fn fields(self) -> &'static str {
        match self{
Self::Trigger=>"name script triggerType conditonLineDelta mStayOpen mCommand packageName mFgColor mBgColor mSoundFile colorTriggerFgColor colorTriggerBgColor regexCodeList regexCodePropertyList",
Self::Timer=>"name script command packageName time",
Self::Alias=>"name script command packageName regex",
Self::Action=>"name packageName script css commandButtonUp commandButtonDown icon orientation location posX posY mButtonState sizeX sizeY buttonColumn buttonFillerOffset buttonRotation",
Self::Script=>"name packageName script eventHandlerList",
Self::Key=>"name packageName script command keyCode keyModifier"
}
    }
}

/// A folder or leaf in a single automation section. Flags absent from the
/// set serialize as "no". Only schema-defined field names reach the file.
#[derive(Default, Debug)]
pub struct Item {
    pub flags: BTreeSet<String>,
    pub values: BTreeMap<String, String>,
    pub lists: BTreeMap<String, Vec<String>>,
    pub children: Vec<Item>,
}
/// Everything one exported file can hold.
#[derive(Default, Debug)]
pub struct Profile {
    pub variables: Option<Variables>,
    pub host: Option<Host>,
    pub items: BTreeMap<Kind, Vec<Item>>,
}

#[derive(Default, Debug)]
pub struct Host(pub BTreeMap<String, String>);
/// Saved Lua variables, with the names Mudlet hides or leaves out when saving.
#[derive(Default, Debug)]
pub struct Variables {
    pub hidden: Vec<String>,
    pub left_out: Vec<String>,
    pub saved: Vec<Variable>,
}
/// One Lua variable. The types are Lua type numbers, and 5 is a table that holds `children`.
#[derive(Debug)]
pub struct Variable {
    pub name: String,
    pub key_type: u8,
    pub value: String,
    pub value_type: u8,
    pub children: Vec<Variable>,
}
impl Variables {
    fn write(&self, out: &mut String) -> io::Result<()> {
        out.push_str("<VariablePackage>");
        for (tag, names) in [("HiddenVariables", &self.hidden), ("LeftOutVariables", &self.left_out)] {
            out.push_str(&format!("<{tag}>"));
            for name in names {
                element(out, "name", name);
            }
            out.push_str(&format!("</{tag}>"));
        }
        for var in &self.saved {
            var.write(out, 0)?;
        }
        out.push_str("</VariablePackage>\n");
        Ok(())
    }
}
/// Mudlet LuaInterface::scmMaxTableDepth.
pub const MAX_TABLE_DEPTH: usize = 99;
impl Variable {
    fn write(&self, out: &mut String, depth: usize) -> io::Result<()> {
        if depth > MAX_TABLE_DEPTH {
            return Err(invalid("saved variables nested too deeply"));
        }
        let tag = if self.value_type == 5 {
            "VariableGroup"
        } else {
            "Variable"
        };
        out.push_str(&format!("<{tag}>"));
        element(out, "name", &self.name);
        element(out, "keyType", &self.key_type.to_string());
        element(out, "value", &self.value);
        element(out, "valueType", &self.value_type.to_string());
        for child in &self.children {
            child.write(out, depth + 1)?;
        }
        out.push_str(&format!("</{tag}>"));
        Ok(())
    }
}
impl Host {
    fn write(&self, out: &mut String) {
        // Fixed field lists prevent accidentally persisting credentials or
        // dynamically named settings when the client's config grows.
        const ATTRIBUTES: &str = "autoClearCommandLineAfterSend HighlightHistory commandEchoMode printCommand \
 USE_IRE_DRIVER_BUGFIX mUSE_UNIX_EOL mEchoLuaErrors AmbigousWidthGlyphsToBeWide mRawStreamDump \
 mIsLoggingTimestamps mAlertOnNewData mFORCE_NO_COMPRESSION mFORCE_GA_OFF mEnableGMCP mEnableMSSP \
 mEnableMSDP mEnableMSP mEnableMTTS mEnableMNES mEnableMXP mEnableNAWS mUndoServerWrap mEnableCHARSET \
 mEnableNEWENVIRON mAcceptServerGUI mAcceptServerMedia mMapperShowGrid mMapperStitchAreas \
 mMapperDeletedRoomExitsAsStubs mMapperShowRoomBorders mMapperShowSpecialExitMarkers mVersionInTTYPE \
 mPromptedForVersionInTTYPE mForceMXPProcessorOn mPromptedForMXPProcessorOn mRoomSize mLineSize \
 mRoomBorderSize mBubbleMode mShowRoomIDs mShowPanel mShow3DView mapStyle mEditorAutoComplete \
 mAskTlsAvailable mServerMayRedefineColors CompactInputLine CommandLineHistorySaveSize \
 lazyCaptureGlobals announceIncomingText advertiseScreenReader accessibleLabels enableOSC8Hyperlinks \
 f3SearchEnabled enableClosedCaption caretShortcut ControlCharacterHandling Large2DMapAreaExitArrows";
        const ELEMENTS: &str = "name borderTopHeight borderBottomHeight borderLeftWidth borderRightWidth \
 wrapAt wrapIndentCount wrapHangingIndentCount undoServerWrapWidth consoleBufferSize useMaxConsoleBufferSize \
 mFgColor mBgColor mBlack mLightBlack mRed mLightRed mBlue mLightBlue mGreen mLightGreen mYellow mLightYellow \
 mCyan mLightCyan mMagenta mLightMagenta mWhite mLightWhite mDisplayFont mCommandSeparator";
        out.push_str("<HostPackage><Host");
        attr(out, "mProxyPassword", "");
        for key in ATTRIBUTES.split_whitespace() {
            if let Some(value) = self.0.get(key) {
                attr(out, key, value);
            }
        }
        out.push('>');
        for key in ELEMENTS.split_whitespace() {
            if let Some(value) = self.0.get(key) {
                element(out, key, value);
            }
        }
        out.push_str("</Host></HostPackage>\n");
    }
}
fn escape(out: &mut String, s: &str, attribute: bool) {
    for ch in s.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            '\r' => out.push_str("&#13;"),
            '\n' if attribute => out.push_str("&#10;"),
            '\t' if attribute => out.push_str("&#9;"),
            '\n' | '\t' => out.push(ch),
            '\0'..='\x1f' | '\x7f' => {
                out.push('\u{fffc}');
                out.push(if ch == '\x7f' {
                    '\u{2421}'
                } else {
                    char::from_u32(0x2400 + ch as u32).unwrap()
                });
            }
            '\u{fffe}' | '\u{ffff}' => out.push('\u{fffd}'),
            _ => out.push(ch),
        }
    }
}
fn element(out: &mut String, name: &str, value: &str) {
    out.push('<');
    out.push_str(name);
    out.push('>');
    escape(out, value, false);
    out.push_str("</");
    out.push_str(name);
    out.push('>');
}
fn attr(out: &mut String, key: &str, value: &str) {
    out.push(' ');
    out.push_str(key);
    out.push_str("=\"");
    escape(out, value, true);
    out.push('"');
}
fn yes(value: bool) -> &'static str {
    if value {
        "yes"
    } else {
        "no"
    }
}
impl Item {
    fn write(&self, out: &mut String, k: Kind, depth: usize) -> io::Result<()> {
        if depth > super::MAX_GROUPS {
            return Err(invalid("automation groups nested too deeply"));
        }
        let tag = if self.flags.contains("isFolder") {
            format!("{}Group", k.tag())
        } else {
            k.tag().to_owned()
        };
        out.push('<');
        out.push_str(&tag);
        for key in ["isActive", "isFolder"].into_iter().chain(k.flags().split_whitespace()) {
            attr(out, key, yes(self.flags.contains(key)));
        }
        out.push('>');
        for key in k.fields().split_whitespace() {
            match key {
                "regexCodeList" | "regexCodePropertyList" | "eventHandlerList" => {
                    out.push_str(&format!("<{key}>"));
                    let child = if key == "regexCodePropertyList" {
                        "integer"
                    } else {
                        "string"
                    };
                    for value in self.lists.get(key).into_iter().flatten() {
                        element(out, child, value);
                    }
                    out.push_str(&format!("</{key}>"));
                }
                _ => element(out, key, self.values.get(key).map_or("", String::as_str)),
            }
        }
        for c in &self.children {
            c.write(out, k, depth + 1)?;
        }
        out.push_str(&format!("</{tag}>"));
        Ok(())
    }
}
impl Profile {
    /// Writes the file in the section order of Mudlet. Fails when tables are nested deeper than `MAX_TABLE_DEPTH`.
    pub fn xml(&self) -> io::Result<String> {
        let mut out = String::from(
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<!DOCTYPE MudletPackage>\n<MudletPackage version=\"1.001\">\n",
        );
        if let Some(host) = &self.host {
            host.write(&mut out);
        }
        for k in Kind::ALL {
            let tag = format!("{}Package", k.tag());
            out.push_str(&format!("<{tag}>"));
            for i in self.items.get(&k).into_iter().flatten() {
                i.write(&mut out, k, 0)?;
            }
            out.push_str(&format!("</{tag}>\n"));
        }
        if let Some(vars) = &self.variables {
            vars.write(&mut out)?;
        }
        out.push_str("</MudletPackage>\n");
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Package;
    use roxmltree::{Document, Node};
    #[test]
    fn host_exports_only_portable_fields() {
        let mut h = Host::default();
        for (key, value) in [
            ("mProxyPassword", "private"),
            ("password", "private"),
            ("accessToken", "private"),
            ("mProxyUsername", "private"),
            ("name", "a&b"),
            ("commandEchoMode", "2"),
            ("enableOSC8Hyperlinks", "no"),
            ("wrapAt", "99"),
            ("mCommandSeparator", "<&"),
            ("mDoubleClickIgnore", "'\t\"<&"),
        ] {
            h.0.insert(key.into(), value.into());
        }
        let xml = Profile {
            host: Some(h),
            ..Profile::default()
        }
        .xml()
        .unwrap();
        assert!(!xml.contains("private"));
        let clean = xml.replace("<!DOCTYPE MudletPackage>", "");
        let d = Document::parse(&clean).unwrap();
        let h = d.descendants().find(|n| n.has_tag_name("Host")).unwrap();
        assert_eq!(h.attribute("mProxyPassword"), Some(""));
        assert_eq!(h.attribute("mDoubleClickIgnore"), None);
        assert_eq!(h.attribute("enableOSC8Hyperlinks"), Some("no"));
        assert_eq!(h.attribute("commandEchoMode"), Some("2"));
        for (key, value) in [("name", "a&b"), ("mCommandSeparator", "<&"), ("wrapAt", "99")] {
            assert_eq!(crate::child_text(h, key), value);
        }
    }
    #[test]
    fn nested_variables_and_visibility() {
        let vars = Variables {
            hidden: vec!["hide&".into()],
            left_out: vec!["exclude".into()],
            saved: vec![Variable {
                name: "bag".into(),
                key_type: 4,
                value: String::new(),
                value_type: 5,
                children: vec![Variable {
                    name: "1".into(),
                    key_type: 3,
                    value: "<tea>".into(),
                    value_type: 4,
                    children: vec![],
                }],
            }],
        };
        let xml = Profile {
            variables: Some(vars),
            ..Profile::default()
        }
        .xml()
        .unwrap();
        assert!(xml.contains("<HiddenVariables><name>hide&amp;</name></HiddenVariables><LeftOutVariables><name>exclude</name></LeftOutVariables>"));
        assert!(xml.contains("<VariableGroup><name>bag</name><keyType>4</keyType><value></value><valueType>5</valueType><Variable><name>1</name><keyType>3</keyType><value>&lt;tea&gt;</value><valueType>4</valueType></Variable></VariableGroup>"));
    }
    const SAMPLE: &str = include_str!("../tests/items.xml");
    fn item_from_node(n: Node<'_, '_>) -> Item {
        let mut item = Item::default();
        for a in n.attributes() {
            if a.value() == "yes" {
                item.flags.insert(a.name().to_owned());
            }
        }
        for c in n.children().filter(Node::is_element) {
            let name = c.tag_name().name();
            if c.has_attribute("isFolder") {
                item.children.push(item_from_node(c));
            } else if matches!(name, "regexCodeList" | "regexCodePropertyList" | "eventHandlerList") {
                item.lists.insert(
                    name.into(),
                    c.children()
                        .filter(Node::is_element)
                        .map(|v| v.text().unwrap_or_default().into())
                        .collect(),
                );
            } else {
                item.values.insert(name.into(), c.text().unwrap_or_default().into());
            }
        }
        item
    }
    fn compare(a: Node<'_, '_>, b: Node<'_, '_>) {
        assert_eq!(a.tag_name(), b.tag_name());
        assert_eq!(a.attributes().len(), b.attributes().len());
        for attr in a.attributes() {
            assert_eq!(b.attribute(attr.name()), Some(attr.value()));
        }
        let nodes = a.children().filter(Node::is_element);
        assert_eq!(nodes.clone().count(), b.children().filter(Node::is_element).count());
        if a.first_element_child().is_none() {
            assert_eq!(a.text().unwrap_or_default(), b.text().unwrap_or_default());
        }
        for (x, y) in nodes.zip(b.children().filter(Node::is_element)) {
            compare(x, y);
        }
    }
    #[test]
    fn upstream_item_trees() {
        let d = Document::parse(SAMPLE).unwrap();
        let mut profile = Profile::default();
        for section in d.root_element().children().filter(Node::is_element) {
            let kind = Kind::ALL
                .into_iter()
                .find(|k| format!("{}Package", k.tag()) == section.tag_name().name())
                .unwrap();
            profile.items.insert(
                kind,
                section
                    .children()
                    .filter(Node::is_element)
                    .map(item_from_node)
                    .collect(),
            );
        }
        let xml = profile.xml().unwrap();
        let clean = xml.replace("<!DOCTYPE MudletPackage>", "");
        let actual = Document::parse(&clean).unwrap();
        compare(d.root_element(), actual.root_element());
        let a = Package::from_xml("items", SAMPLE.as_bytes()).unwrap();
        let b = Package::from_xml("items", xml.as_bytes()).unwrap();
        assert_eq!(a.scripts, b.scripts);
        assert_eq!(a.triggers, b.triggers);
        assert_eq!(a.timers, b.timers);
        assert_eq!(a.buttons, b.buttons);
        assert_eq!(a.aliases, b.aliases);
        assert_eq!(a.keys, b.keys);
    }
    #[test]
    fn xml_noncharacters_are_replaced_and_literal_whitespace_round_trips() {
        let mut profile = Profile::default();
        let mut item = Item::default();
        item.flags.insert("isActive".into());
        item.values.insert("script".into(), "a\u{fffe}b\u{ffff}\n\tc".into());
        profile.items.insert(Kind::Script, vec![item]);
        let xml = profile.xml().unwrap();
        assert!(xml.contains("a\u{fffd}b\u{fffd}\n\tc"));
        assert_eq!(
            Package::from_xml("controls", xml.as_bytes()).unwrap().scripts[0].code,
            "a\u{fffd}b\u{fffd}\n\tc"
        );
    }

    #[test]
    fn controls_and_big_script() {
        let mut p = Profile::default();
        let mut i = Item::default();
        i.flags.insert("isActive".into());
        let body = format!("{}]]>&<\"'\r\n\t\0\x01\x1b\x1f\x7fend", "x".repeat(1024 * 1024));
        i.values.insert("script".into(), body.clone());
        p.items.insert(Kind::Script, vec![i]);
        let xml = p.xml().unwrap();
        assert!(xml.contains("\u{fffc}\u{2400}\u{fffc}\u{2401}"));
        assert_eq!(Package::from_xml("big", xml.as_bytes()).unwrap().scripts[0].code, body);
    }
}
