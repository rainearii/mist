//! Tells a player who quits the game from a game that goes down.
use std::time::{Duration, Instant};

/// Some games take a while to let a player go, or ask first.
const LONGEST: Duration = Duration::from_secs(60);

/// First words that end a session: MUDs of most families, the login menus of Tsunami and CircleMUD
/// (`q`, `0`), MUSH and MOO (`QUIT`, `LOGOUT`, `@quit`), Iron Realms and MUD2 (`qq`), Duris and Diku (`camp`, `rent`).
const QUIT: [&str; 17] = [
    "quit",
    "quit!",
    "@quit",
    "qu",
    "qui",
    "q",
    "qq",
    "0",
    "logout",
    "@logout",
    "logoff",
    "exit",
    "disconnect",
    "bye",
    "goodbye",
    "camp",
    "rent",
];

#[derive(Clone, Copy, Default)]
pub(crate) struct Leaving(Option<Instant>);

impl Leaving {
    /// Takes each command that a line of the player sent.
    pub fn sent(&mut self, command: &str, now: Instant) {
        let command = command.trim().to_lowercase();
        let mut words = command.split_whitespace();
        let first = words.next().unwrap_or_default();
        if QUIT.contains(&first) || first == "log" && matches!(words.next(), Some("out" | "off")) {
            self.0 = Some(now);
        } else if !matches!(first, "" | "y" | "yes") {
            // The player plays on, perhaps because the game refused.
            self.0 = None;
        }
    }

    pub fn at(&self, now: Instant) -> bool {
        self.0.is_some_and(|sent| now.saturating_duration_since(sent) < LONGEST)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_quit_command_as_the_last_line_counts() {
        let start = Instant::now();
        let after = |commands: &[&str], seconds| {
            let mut leaving = Leaving::default();
            for command in commands {
                leaving.sent(command, start);
            }
            leaving.at(start + Duration::from_secs(seconds))
        };
        for quit in [
            &["quit"][..],
            &["QUIT"],
            &[" quit for real "],
            &["logout"],
            &["log out"],
            &["@quit"],
            &["qq"],
            &["look", "quit"],
            // Tsunami goes back to its menu first.
            &["logout", "q"],
            &["quit", "0"],
            &["quit", "yes"],
            &["quit", "Y", ""],
        ] {
            assert!(after(quit, 0) && after(quit, 59), "{quit:?}");
            assert!(!after(quit, 60), "{quit:?}");
        }
        for play in [
            &[][..],
            &[""],
            &["yes"],
            &["kill orc"],
            &["say quit"],
            &["quiet"],
            &["log"],
            &["log in"],
            // The game refused to let them go.
            &["quit", "kill orc"],
            // Another character from Tsunami's menu.
            &["logout", "1"],
        ] {
            assert!(!after(play, 0), "{play:?}");
        }
    }
}
