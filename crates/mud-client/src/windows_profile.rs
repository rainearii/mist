//! A profile must name an ordinary directory component on Windows.
//! DOS device names remain special even before extensions and spaces.
pub fn valid(name: &str) -> bool {
    if name.is_empty()
        || name.ends_with(['.', ' '])
        || name.contains(|c: char| c.is_control() || "<>:\"/\\|?*".contains(c))
    {
        return false;
    }
    let stem = name
        .split('.')
        .next()
        .unwrap_or_default()
        .trim_end_matches(' ')
        .to_ascii_uppercase();
    if matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$") {
        return false;
    }
    !matches!(
        stem.strip_prefix("COM").or_else(|| stem.strip_prefix("LPT")),
        Some("1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" | "¹" | "²" | "³")
    )
}

#[cfg(test)]
mod tests {
    use super::valid;

    #[test]
    fn rejects_device_aliases_and_invalid_windows_components() {
        for name in [
            "",
            ".",
            "..",
            "Nul.json",
            "con .txt",
            "AUX",
            "CONOUT$",
            "com1",
            "lpt².log",
            "deck.",
            "port ",
            "a:b",
            "a|b",
            "x/y",
            "a\\b",
            "a\0",
        ] {
            assert!(!valid(name), "{name:?}");
        }
        for name in [
            "My captain",
            "console",
            "旅人",
            "LPT10",
            "combat",
            ".harbour",
            "star.船",
        ] {
            assert!(valid(name), "{name:?}");
        }
    }
}
