//! Track the CLI's real character grid independently of Lua's virtual canvas.
pub mod editor;
#[cfg(unix)]
mod unix;
#[cfg(unix)]
use unix as platform;
#[cfg(windows)]
mod windows;
#[cfg(windows)]
use windows as platform;
#[cfg(any(windows, test))]
mod win_keys;
use mud_client::Session;
use std::io::{self, IsTerminal};
use std::time::{Duration, Instant};

pub struct Terminal {
    next: Instant,
}

impl Terminal {
    pub fn new(cli: bool) -> Option<Self> {
        (cli && io::stdin().is_terminal() && io::stdout().is_terminal()).then(|| Self { next: Instant::now() })
    }

    // Sample immediately on each connection, then at most twice a second.
    // The Telnet layer suppresses unchanged sizes and waits for DO NAWS.
    pub fn refresh(&mut self, session: &mut Session) {
        let now = Instant::now();
        if now >= self.next {
            self.next = now + Duration::from_millis(500);
            if let Ok(size) = platform::size() {
                apply(session, size);
            }
        }
    }

    pub fn next_check(&self) -> Duration {
        self.next.saturating_duration_since(Instant::now())
    }
}

fn apply(session: &mut Session, (cols, rows): (u16, u16)) {
    // Some pseudo-terminals have no dimensions until the first resize.
    if cols > 0 && rows > 0 {
        session.set_window_size(cols, rows);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn terminal_dimensions_are_negotiated_then_only_sent_on_valid_changes() {
        let mut session = Session::new("test", ".".as_ref()).unwrap();
        session.connect("localhost", 23);
        let mut size = (111, 42);
        apply(&mut session, size);
        assert!(session.take_output().is_empty());
        session.receive(&[255, 253, 31]).unwrap();
        assert_eq!(
            session.take_output(),
            [255, 251, 31, 255, 250, 31, 0, 111, 0, 42, 255, 240]
        );
        apply(&mut session, size);
        size.1 = 0;
        apply(&mut session, size);
        assert!(session.take_output().is_empty());
        size.1 = 43;
        apply(&mut session, size);
        assert_eq!(session.take_output(), [255, 250, 31, 0, 111, 0, 43, 255, 240]);
    }
}
