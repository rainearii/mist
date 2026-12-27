// Only catalog links and fixed web search endpoints may open externally. The game
// webview denies every other popup except its own separate windows (own_windows.rs)
// and stays on the local console origin.
use tauri::Url;

#[derive(serde::Deserialize)]
struct Entry {
    preview: String,
    source: String,
}

fn catalog() -> &'static [Entry] {
    static ENTRIES: std::sync::OnceLock<Vec<Entry>> = std::sync::OnceLock::new();
    ENTRIES.get_or_init(|| serde_json::from_str(include_str!("../../ui/dist/fonts.json")).unwrap_or_default())
}

fn allowed(url: &Url) -> bool {
    // Match the complete canonical prefix, including host and path. Only
    // accept a single URLSearchParams-encoded query from the review dialog.
    if let Some((base, query)) = url.as_str().split_once("?q=") {
        if matches!(
            base,
            "https://www.google.com/search" | "https://duckduckgo.com/" | "https://www.bing.com/search"
        ) && !query.is_empty()
            && query.len() <= 512 * 9
            && query
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"*-._+%".contains(&b))
        {
            return true;
        }
    }
    url.scheme() == "https"
        && catalog()
            .iter()
            .any(|e| url.as_str() == e.preview || url.as_str() == e.source)
}

/// Opens the link in the system browser. Links outside the allowed list are ignored without a message.
pub(super) fn open(url: &Url) {
    if !allowed(url) {
        return;
    }
    #[cfg(windows)]
    {
        use windows::{
            core::{w, HSTRING, PCWSTR},
            Win32::UI::{Shell::ShellExecuteW, WindowsAndMessaging::SW_SHOWNORMAL},
        };
        let target = HSTRING::from(url.as_str());
        // SAFETY: target remains alive for the call. No command line is constructed.
        unsafe { ShellExecuteW(None, w!("open"), &target, PCWSTR::null(), PCWSTR::null(), SW_SHOWNORMAL) };
    }
    #[cfg(not(windows))]
    {
        let opener = if cfg!(target_os = "macos") { "open" } else { "xdg-open" };
        let url = url.clone();
        std::thread::spawn(move || {
            let _ = std::process::Command::new(opener).arg(url.as_str()).status();
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn reviewed_search_urls() {
        for base in [
            "https://www.google.com/search",
            "https://duckduckgo.com/",
            "https://www.bing.com/search",
        ] {
            assert!(allowed(&Url::parse(&format!("{base}?q=a+b%26c")).unwrap()));
            for suffix in ["?q=", "?q=a&other=1", "?q=a#fragment", "/other?q=a"] {
                assert!(!allowed(&Url::parse(&format!("{base}{suffix}")).unwrap()));
            }
        }
        for raw in [
            "https://duckduckgo.com.example/?q=a",
            "https://user@duckduckgo.com/?q=a",
            "http://duckduckgo.com/?q=a",
        ] {
            assert!(!allowed(&Url::parse(raw).unwrap()));
        }
    }

    #[test]
    fn only_exact_catalog_pages_open() {
        assert!(!catalog().is_empty());
        for e in catalog() {
            for raw in [&e.preview, &e.source].into_iter().filter(|s| !s.is_empty()) {
                assert!(allowed(&Url::parse(raw).unwrap()), "{raw}");
            }
        }
        for raw in [
            "file:///tmp/font",
            "https://www.programmingfonts.org/#unknown",
            "https://www.programmingfonts.org/?other#hack",
            "https://example.org/",
        ] {
            assert!(!allowed(&Url::parse(raw).unwrap()));
        }
    }
}
