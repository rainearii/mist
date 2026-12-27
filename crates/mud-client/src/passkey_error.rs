// Only these fixed strings may cross the desktop startup diagnostic boundary.
pub const NETWORK: &str = "Tsunami passkey: could not reach client.thebigwave.net on port 443.";
pub const TLS: &str = "Tsunami passkey: the secure connection could not be verified.";
pub const SOCKET: &str = "Tsunami passkey: WebSocket negotiation failed.";
pub const LOCAL: &str = "Tsunami passkey: could not prepare the local callback.";
pub const PENDING: &str = "Tsunami passkey: the gateway did not issue a valid sign-in request. No browser was opened.";
pub const OPEN: &str =
    "Tsunami passkey: could not start the browser. On Windows, try choosing your browser executable.";
#[cfg(windows)]
pub const PICK: &str =
    "Tsunami passkey: browser selection cancelled or unsupported. Choose the installed browser executable.";
pub const CALLBACK: &str = "Tsunami passkey: the connection closed before the browser returned approval.";
pub const GAME: &str = "Tsunami passkey: browser approval received, but the gateway did not confirm game login.";
pub const EXPIRED: &str = "Tsunami passkey: sign-in timed out. Start a new attempt.";
