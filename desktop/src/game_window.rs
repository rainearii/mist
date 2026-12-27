//! What a game page is told about its window, and what it can ask for.
//!
//! The page has no launcher commands. It asks by opening a popup that is always
//! denied, so only the fixed addresses below mean anything. The one popup that does
//! open is a separate window: see `own_windows`.
use tauri::Webview;

pub const ON_TOP: &str = "about:blank#mist-OnTop";
pub const NOT_ON_TOP: &str = "about:blank#mist-NotOnTop";
/// The player clicked a game that shows next to the active one.
pub const PANE: &str = "about:blank#mist-Pane";

/// Asks for the connection manager. The next game opened there joins this window.
pub const CONNECTIONS: &str = "about:blank#mist-Connections";
/// Asks for the menu of the other windows. The app shows it, so the page never learns their games.
pub const MOVE: &str = "about:blank#mist-MoveTab";

/// Runs before the page. `pane` is empty while the game has the window to itself.
pub const SCRIPT: &str = r#"
    window.mistWindow = {onTop:false, pane:"", windows:true, tabs:0, manager:false, others:false};
    window.addEventListener("mousedown", event => {
        if (event.isTrusted && window.mistWindow.pane === "other") window.open("about:blank#mist-Pane", "_blank");
    }, true);
"#;

/// Keeps the page from leaving for another site. The window refuses that too,
/// but WebView2 asks it only when the request is already on its way, and the
/// address can carry anything the page knows. Takes what it needs before the
/// page runs, so that the page cannot replace it.
pub const STAY: &str = r#"
    (() => {
        if (!window.navigation || location.protocol === "tauri:" || location.hostname === "tauri.localhost") return;
        const {apply} = Reflect, Address = URL, here = location.origin;
        const getter = (type, name) => Object.getOwnPropertyDescriptor(type.prototype, name).get;
        const destination = getter(NavigateEvent, "destination"), url = getter(NavigationDestination, "url");
        const origin = getter(URL, "origin"), protocol = getter(URL, "protocol");
        const stop = Event.prototype.preventDefault;
        navigation.addEventListener("navigate", event => {
            const next = new Address(apply(url, apply(destination, event, []), []));
            const scheme = apply(protocol, next, []);
            if (scheme === "about:" || scheme === "blob:" || scheme === "data:") return;
            if (here === "null" || apply(origin, next, []) !== here) apply(stop, event, []);
        });
    })();
"#;

/// `tabs` is the height in screen pixels of the tab strip that the page makes room for.
/// `others` is whether there are more windows with tabs, and nothing for a window without tabs.
pub fn state(on_top: bool, pane: &str, tabs: u32, others: Option<bool>) -> String {
    debug_assert!(matches!(pane, "" | "active" | "other"));
    let (manager, others) = (others.is_some(), others == Some(true));
    format!("window.mistWindow={{onTop:{on_top},pane:\"{pane}\",windows:true,tabs:{tabs},manager:{manager},others:{others}}};window.dispatchEvent(new Event(\"mist-window\"))")
}

/// Best effort: the next change or page load tells it again.
pub fn tell(view: &Webview, on_top: bool, pane: &str, tabs: u32, others: Option<bool>) {
    let _ = view.eval(state(on_top, pane, tabs, others));
}
