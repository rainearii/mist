// Only these fixed strings may cross the desktop startup diagnostic boundary.
// They never name the game or its site, which the player chose.
pub const NETWORK: &str = "Passkey sign-in: could not reach the game's sign-in site.";
pub const TLS: &str = "Passkey sign-in: the secure connection to the sign-in site could not be verified.";
pub const SOCKET: &str = "Passkey sign-in: the site refused the connection. It may not offer sign-in for this game.";
pub const LOCAL: &str = "Passkey sign-in: could not prepare the local callback.";
pub const PENDING: &str = "Passkey sign-in: the site did not issue a valid sign-in request. No browser was opened.";
pub const OPEN: &str =
    "Passkey sign-in: could not start the browser. On Windows, try choosing your browser executable.";
#[cfg(windows)]
pub const PICK: &str =
    "Passkey sign-in: browser selection cancelled or unsupported. Choose the installed browser executable.";
pub const CALLBACK: &str = "Passkey sign-in: the connection closed before the browser returned approval.";
pub const SITE: &str =
    "Passkey sign-in: stopped, because the browser signed in at a different site from the one you chose.";
pub const GAME: &str = "Passkey sign-in: browser approval received, but the game did not confirm the login.";
pub const EXPIRED: &str = "Passkey sign-in: it took too long. Start a new attempt.";
