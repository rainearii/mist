//! The browser version's login form, which a password manager can fill in.
//! The page shows it until the player has logged in, by form or by hand. A
//! submitted login is kept only until it is sent. The password takes the
//! private path that history, recordings and Lua never see.
use super::*;
use crate::auto_login::greeted;
use crate::saved_login::Login;
use mud_lua::automation::Outgoing;

/// A prompt that is withdrawn at once was not a password question.
const SETTLE: Duration = Duration::from_millis(500);
/// Some games show typing for a moment before they ask again.
const SHOWN: Duration = Duration::from_secs(1);
/// Typing is still hidden this long after the password: it was refused.
const ANSWER: Duration = Duration::from_secs(3);
/// A password question this soon after a login means that it was refused.
const REFUSED: Duration = Duration::from_secs(30);
const PROMPT: Duration = Duration::from_secs(60);
const POLL: Duration = Duration::from_millis(100);

const ASK: &str = "ask";
const AGAIN: &str = "again";
const LATE: &str = "late";
const OTHER: &str = "other";

struct Pending {
    login: Login,
    since: Instant,
    named: bool,
}

/// What is known about one connection.
struct Game {
    revision: u64,
    note: &'static str,
    /// The last line that was not hidden, which names the player.
    line: Option<String>,
    pending: Option<Pending>,
    sent: Option<Instant>,
    hidden: Option<Instant>,
    /// The player answered while typing was hidden.
    answered: bool,
    shown: Option<Instant>,
    done: Option<Instant>,
}

pub(super) struct PageLogin {
    report: Box<dyn Fn(&str)>,
    reported: &'static str,
    game: Option<Game>,
}

impl PageLogin {
    /// `report` gets each new state, for `web/play.js`.
    pub fn new(report: Box<dyn Fn(&str)>) -> Self {
        Self {
            report,
            reported: "off",
            game: None,
        }
    }

    pub fn connected(&mut self, session: &Session) {
        self.game = Some(Game {
            revision: session.incoming_revision,
            note: ASK,
            line: None,
            pending: None,
            sent: None,
            hidden: None,
            answered: false,
            shown: None,
            done: None,
        });
    }

    pub fn disconnected(&mut self) {
        self.game = None;
        self.say("off");
    }

    pub fn submit(&mut self, login: Login, now: Instant) {
        if let Some(game) = self.game.as_mut().filter(|game| game.done.is_none()) {
            game.sent = None;
            game.pending = Some(Pending {
                login,
                since: now,
                named: false,
            });
        }
    }

    /// The player types the login, so the form must not add to it. `line` is
    /// absent when typing was hidden.
    pub fn typed(&mut self, line: Option<&str>) {
        if let Some(game) = &mut self.game {
            game.pending = None;
            game.answered |= line.is_none() && game.hidden.is_some();
            if let Some(line) = line.filter(|_| game.done.is_none()) {
                game.line = Some(line.to_owned());
            }
        }
    }

    fn say(&mut self, state: &'static str) {
        if self.reported != state {
            self.reported = state;
            (self.report)(state);
        }
    }

    /// Returns how soon it must be called again without other events.
    pub fn tick(&mut self, session: &mut Session, now: Instant) -> Option<Duration> {
        let game = self.game.as_mut()?;
        game.watch(session.remote_echo, now);
        game.send(session, now);
        let busy = game.pending.is_some() || game.sent.is_some();
        let state = match game.done {
            Some(_) => "done",
            None if busy => "wait",
            None => game.note,
        };
        let waiting = game.done.is_none() && (busy || game.shown.is_some());
        self.say(state);
        waiting.then_some(POLL)
    }
}

impl Game {
    /// Typing that was hidden and is visible again means that the game took
    /// the password, whoever sent it.
    fn watch(&mut self, hidden: bool, now: Instant) {
        let past = |since: Instant, limit: Duration| now.duration_since(since) >= limit;
        match (hidden, self.hidden) {
            (true, None) => {
                self.hidden = Some(now);
                // Later questions, such as for a new password, are the player's.
                if self.done.is_none_or(|at| !past(at, REFUSED)) {
                    if self.shown.take().is_some() && self.sent.take().is_some() {
                        self.note = AGAIN;
                    }
                    self.done = None;
                }
            }
            (false, Some(since)) => {
                self.hidden = None;
                let answered = std::mem::take(&mut self.answered);
                if answered || self.sent.is_some() || past(since, SETTLE) {
                    self.shown = Some(now);
                }
            }
            _ => {}
        }
        if self.done.is_none() && self.shown.is_some_and(|at| past(at, SHOWN)) {
            self.done = Some(now);
            self.pending = None;
            self.line = None;
        }
        if hidden && self.sent.is_some_and(|at| past(at, ANSWER)) {
            self.sent = None;
            self.note = AGAIN;
        }
    }

    fn send(&mut self, session: &mut Session, now: Instant) {
        let Some(mut pending) = self.pending.take() else { return };
        if now.duration_since(pending.since) >= PROMPT {
            self.note = LATE;
            return;
        }
        if let Some(since) = self.hidden {
            if now.duration_since(since) >= SETTLE {
                // The question belongs to the name that the game was given.
                let other = |line: &String| !line.trim().eq_ignore_ascii_case(pending.login.name.trim());
                if self.line.as_ref().is_some_and(other) {
                    self.note = OTHER;
                } else if session.input(&pending.login.password).is_ok() {
                    self.sent = Some(now);
                }
                return;
            }
        } else if !pending.named && greeted(session, self.revision) {
            pending.named = true;
            let name = pending.login.name.clone();
            self.line = Some(name.clone());
            let mut state = session.profile.automation.borrow_mut();
            state.outbox.push(Outgoing::Command(name.clone()));
            state.command_echoes.push(name);
        }
        self.pending = Some(pending);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{cell::RefCell, rc::Rc};
    use zeroize::Zeroizing;

    const MASK: &[u8] = &[255, 251, 1];
    const UNMASK: &[u8] = &[255, 252, 1];

    struct Play {
        _home: tempfile::TempDir,
        session: Session,
        form: PageLogin,
        said: Rc<RefCell<Vec<String>>>,
        now: Instant,
    }

    impl Play {
        fn new() -> Self {
            let home = tempfile::tempdir().unwrap();
            let mut options = parse(["game.example", "4000"].into_iter().map(OsString::from))
                .unwrap()
                .unwrap();
            options.home = home.path().to_owned();
            let relay = script_io::peers::Relay::new(false);
            let mut session = prepare(&options, &relay, None).unwrap().session;
            session
                .lua
                .load(
                    r#"sent = {}
                    registerAnonymousEventHandler("sysDataSendRequest", function(_, text) sent[#sent+1] = text end)"#,
                )
                .exec()
                .unwrap();
            session.connect_with_transport("game.example", 4000, mud_client::Transport::Telnet);
            let said = Rc::new(RefCell::new(Vec::new()));
            let log = said.clone();
            let mut form = PageLogin::new(Box::new(move |state| log.borrow_mut().push(state.into())));
            form.connected(&session);
            let mut play = Self {
                _home: home,
                session,
                form,
                said,
                now: Instant::now(),
            };
            play.after(0);
            play
        }

        fn greeted() -> Self {
            let mut play = Self::new();
            play.receive(b"By what name are you known?\r\n");
            play
        }

        fn after(&mut self, millis: u64) -> String {
            self.now += Duration::from_millis(millis);
            self.form.tick(&mut self.session, self.now);
            let sent = self.session.take_output().into_iter();
            sent.filter(|b| b.is_ascii_graphic() || *b == b'\n')
                .map(char::from)
                .collect()
        }

        fn receive(&mut self, bytes: &[u8]) -> String {
            self.session.receive(bytes).unwrap();
            self.after(0)
        }

        fn submit(&mut self, name: &str, password: &str) -> String {
            let login = Login {
                name: name.into(),
                password: Zeroizing::new(password.into()),
            };
            self.form.submit(login, self.now);
            self.after(0)
        }

        fn ask(&mut self) -> String {
            self.receive(MASK) + &self.after(500)
        }

        fn state(&self) -> String {
            self.said.borrow().last().unwrap().clone()
        }
    }

    #[tokio::test]
    async fn a_submitted_login_answers_both_questions_and_hides_the_form() {
        let mut play = Play::new();
        assert_eq!(play.state(), "ask");
        // The name waits for the game's first words.
        assert_eq!(play.submit("hero", "s3cret"), "");
        assert_eq!(play.receive(b"By what name are you known?\r\n"), "hero\n");
        assert_eq!(play.receive(MASK), "");
        assert_eq!(play.after(499), "");
        assert_eq!(play.after(1), "s3cret\n");
        play.receive(UNMASK);
        assert_eq!(play.state(), "wait");
        play.after(1000);
        assert_eq!(*play.said.borrow(), ["ask", "wait", "done"]);
        // Changing the password later is the player's.
        play.after(30_000);
        assert_eq!(play.ask(), "");
        assert_eq!(play.state(), "done");
        // Scripts see what the player types from here on, and never the password.
        play.receive(UNMASK);
        play.session.input("look").unwrap();
        let seen: String = play.session.lua.load("return table.concat(sent, '|')").eval().unwrap();
        assert_eq!(seen, "look");
        play.form.disconnected();
        assert_eq!(play.state(), "off");
        play.form.connected(&play.session);
        play.after(0);
        assert_eq!(play.state(), "ask");
    }

    #[tokio::test]
    async fn a_refused_password_brings_the_form_back_and_is_not_repeated() {
        // Games that hide typing throughout, and that show it in between.
        for between in [&[][..], UNMASK] {
            let mut play = Play::greeted();
            assert_eq!(play.submit("hero", "wrong"), "hero\n");
            assert_eq!(play.ask(), "wrong\n");
            play.receive(between);
            play.receive(MASK);
            assert_eq!(play.after(3000), "");
            assert_eq!(play.state(), "again");
            // Still at the password question, so the name is not sent again.
            assert_eq!(play.submit("Hero", "right"), "right\n");
            play.receive(UNMASK);
            play.after(1000);
            assert_eq!(play.state(), "done");
            // Asked again a little later.
            play.after(5000);
            play.receive(MASK);
            assert_eq!(play.state(), "again");
        }
    }

    #[tokio::test]
    async fn a_password_never_answers_for_another_name() {
        let mut play = Play::greeted();
        play.form.typed(Some("villain"));
        play.ask();
        assert_eq!(play.submit("hero", "s3cret"), "");
        assert_eq!(play.state(), "other");
        assert_eq!(play.after(5000), "");
        assert_eq!(play.submit("villain", "s3cret"), "s3cret\n");
    }

    #[tokio::test]
    async fn typing_the_login_by_hand_hides_the_form_too() {
        let mut play = Play::greeted();
        play.form.typed(Some("hero"));
        play.ask();
        assert_eq!(play.state(), "ask");
        play.form.typed(None);
        play.receive(UNMASK);
        play.after(1000);
        assert_eq!(play.state(), "done");
        // A login sent after that has nowhere to go.
        assert_eq!(play.submit("hero", "s3cret"), "");
        assert_eq!(play.ask(), "");
        // A pasted password can be quicker than the wait for the question.
        let mut play = Play::greeted();
        play.receive(MASK);
        play.form.typed(None);
        play.receive(UNMASK);
        play.after(1000);
        assert_eq!(play.state(), "done");
    }

    #[tokio::test]
    async fn the_player_can_take_over_from_the_form() {
        let mut play = Play::greeted();
        assert_eq!(play.submit("hero", "s3cret"), "hero\n");
        play.form.typed(Some("hero"));
        assert_eq!(play.ask(), "");
        assert_eq!(play.state(), "ask");
    }

    #[tokio::test]
    async fn a_password_is_dropped_when_nobody_asks_for_it() {
        let mut play = Play::greeted();
        play.submit("hero", "s3cret");
        play.receive(MASK);
        play.after(200);
        play.receive(UNMASK);
        assert_eq!(play.after(1000), "");
        assert_eq!(play.state(), "wait");
        play.after(60_000);
        assert_eq!(play.state(), "late");
        assert_eq!(play.ask(), "");
        // Nor does it wait for the next connection.
        let mut play = Play::greeted();
        play.submit("hero", "s3cret");
        play.form.disconnected();
        assert!(play.form.game.is_none());
        play.form.connected(&play.session);
        assert_eq!(play.ask(), "");
    }
}
