// Only these fixed texts leave a sign-in, so nothing private can be in one.
pub const READ: &str = "Sign-in: could not read the --oidc file, or it is larger than 16 KB.";
pub const CONFIG: &str = "Sign-in: the --oidc file is not valid.";
pub const OTHER_GAME: &str = "Sign-in: the --oidc file is for another host or port.";
pub const NETWORK: &str = "Sign-in: could not reach the game.";
pub const TLS: &str = "Sign-in: the secure connection to the game could not be verified.";
pub const LOCAL: &str = "Sign-in: could not prepare the sign-in on this computer.";
pub const NOT_OFFERED: &str = "Sign-in: the game does not offer it. No browser was opened.";
pub const GAME: &str = "Sign-in: the game sent an invalid sign-in message.";
pub const CLOSED: &str = "Sign-in: the game closed the connection.";
pub const BROWSER: &str = "Sign-in: could not start the browser.";
pub const PROVIDER: &str = "Sign-in: the sign-in service did not answer correctly.";
pub const DENIED: &str = "Sign-in: refused in the browser.";
pub const EXCHANGE: &str = "Sign-in: the game's website did not accept the sign-in.";
pub const REFUSED: &str = "Sign-in: the game refused it.";
pub const EXPIRED: &str = "Sign-in: timed out. Start a new attempt.";
