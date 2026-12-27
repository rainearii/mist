//! Shared by the terminal client and desktop launcher.
pub const SERVER_ENCODINGS: &[&str] = &[
    "ASCII",
    "UTF-8",
    "ISO-8859-1",
    "ISO-8859-2",
    "ISO-8859-3",
    "ISO-8859-4",
    "ISO-8859-5",
    "ISO-8859-6",
    "ISO-8859-7",
    "ISO-8859-8",
    "ISO-8859-10",
    "ISO-8859-13",
    "ISO-8859-14",
    "ISO-8859-15",
    "ISO-8859-16",
    "windows-874",
    "windows-1250",
    "windows-1251",
    "windows-1252",
    "windows-1253",
    "windows-1254",
    "windows-1255",
    "windows-1256",
    "windows-1257",
    "windows-1258",
    "KOI8-R",
    "KOI8-U",
    "GBK",
    "gb18030",
    "Big5",
    "BIG5-HKSCS",
    "Shift_JIS",
    "EUC-JP",
    "EUC-KR",
    "CP437",
    "CP667",
    "CP737",
    "CP850",
    "CP869",
    "MEDIEVIA",
];

pub fn canonical(label: &str) -> Option<&'static str> {
    match label.trim().to_ascii_lowercase().as_str() {
        "latin1" | "iso_8859-1:1987" => Some("ISO-8859-1"),
        "us-ascii" | "ansi_x3.4-1968" => Some("ASCII"),
        "sjis" => Some("Shift_JIS"),
        "big-5" => Some("Big5"),
        name if name.starts_with("iso") => {
            let suffix = name[3..].trim_start_matches(['-', '_', ' ']);
            SERVER_ENCODINGS
                .iter()
                .copied()
                .find(|e| e.strip_prefix("ISO-") == Some(suffix))
        }
        name if name.starts_with("cp12") => SERVER_ENCODINGS
            .iter()
            .copied()
            .find(|e| e.strip_prefix("windows-") == Some(&name[2..])),
        "utf8" => Some("UTF-8"),
        // Mudlet TTextCodec aliases and internal names (e78d575).
        "m_cp437" | "ibm437" | "437" | "cspc8codepage437" => Some("CP437"),
        "m_cp667" | "mazovia" | "667" | "cp6677" => Some("CP667"),
        "m_cp737" | "737" => Some("CP737"),
        "m_cp850" | "ibm850" | "850" => Some("CP850"),
        "m_cp869" | "ibm869" | "ibm-869" | "869" | "csibm869" | "ibm-869_p100-1995" | "windows-869" | "cp-gr" => {
            Some("CP869")
        }
        "m_medievia" => Some("MEDIEVIA"),
        name => SERVER_ENCODINGS.iter().copied().find(|e| e.eq_ignore_ascii_case(name)),
    }
}
