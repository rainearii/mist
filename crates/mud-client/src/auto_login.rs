//! Types a saved login into the game's own login questions.
//! The name is sent once the game has written something. The password is read
//! and sent only while the game hides typing, once per connection, on the
//! private path that history, recordings and Lua never see.
use super::*;
use crate::saved_login::{self, Login};
use mud_lua::automation::Outgoing;
use zeroize::Zeroizing;

/// Mudlet waits as long before it sends the name.
const GREETING: Duration = Duration::from_secs(2);
const PROMPT: Duration = Duration::from_secs(60);
/// A prompt that is withdrawn at once was not a password question.
const SETTLE: Duration = Duration::from_millis(500);
/// A second password question this soon means that the first was refused.
const REFUSED: Duration = Duration::from_secs(30);
const HANGUP: Duration = Duration::from_secs(10);

const ASKED_AGAIN: &str = "The game asked for a password again.";
const HUNG_UP: &str = "The connection ended right after the saved login was sent.";

type Load = Box<dyn Fn(&str) -> io::Result<Option<Login>>>;

/// Reads the saved login before any script runs. Only Windows answers at once, so only there
/// it is read again for each connection.
#[cfg(not(target_os = "emscripten"))]
pub(super) fn load(options: &Options) -> Option<Loaded> {
    if options.piped_login {
        return Some(piped(io::stdin().lock()));
    }
    (options.saved_login && !cfg!(windows)).then(|| {
        let target = saved_login::target(&options.name, &options.host, options.port, options.tls);
        saved_login::read(&target).map_err(|error| (error.kind(), error.to_string()))
    })
}

/// One line: a login, or a problem to show. An empty line or none means that nothing is saved.
#[cfg(not(target_os = "emscripten"))]
fn piped(input: impl io::BufRead) -> Loaded {
    #[derive(serde::Deserialize)]
    struct Line {
        name: Option<String>,
        password: Option<String>,
        problem: Option<String>,
    }
    // More than the longest login needs. The buffer never grows, which would leave a copy behind.
    const LIMIT: usize = 8192;
    let mut line = Zeroizing::new(Vec::with_capacity(LIMIT));
    let failed = |error: io::Error| (error.kind(), error.to_string());
    io::BufRead::read_until(&mut io::Read::take(input, LIMIT as u64), b'\n', &mut line).map_err(failed)?;
    if line.trim_ascii().is_empty() {
        return Ok(None);
    }
    match serde_json::from_slice(&line) {
        Ok(Line {
            name: Some(name),
            password: Some(password),
            ..
        }) => Ok(Some(Login {
            name,
            password: password.into(),
        })),
        Ok(Line {
            problem: Some(problem), ..
        }) => Err((io::ErrorKind::Other, problem)),
        // The error of serde_json could quote the line.
        _ => Err(failed(io::Error::other("The app sent something else."))),
    }
}

/// The answer of the credential store, kept for reconnects.
pub(super) type Loaded = std::result::Result<Option<Login>, (io::ErrorKind, String)>;

/// The game has written something since `revision`, even an unfinished line.
pub(super) fn greeted(session: &Session, revision: u64) -> bool {
    session.incoming_revision != revision || !session.profile.windows.borrow().main.buffer.pending_units().is_empty()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum State {
    Off,
    Greeting {
        since: Instant,
        revision: u64,
    },
    Named {
        since: Instant,
    },
    Hidden {
        named: Instant,
        since: Instant,
    },
    /// `typed`: the player sent something after the game accepted the password.
    Sent {
        at: Instant,
        shown: bool,
        typed: bool,
    },
}

/// Sends one saved login to the server that it was saved for.
pub(super) struct AutoLogin {
    target: String,
    profile: String,
    load: Load,
    state: State,
    refused: bool,
}

impl AutoLogin {
    /// None unless a saved login was asked for.
    pub fn new(options: &Options) -> Option<Self> {
        options.saved_login.then(|| match options.loaded_login.clone() {
            Some(loaded) => Self::with(
                options,
                Box::new(move |_| loaded.clone().map_err(|(kind, reason)| io::Error::new(kind, reason))),
            ),
            None => Self::with(options, Box::new(saved_login::read)),
        })
    }

    fn with(options: &Options, load: Load) -> Self {
        Self {
            target: saved_login::target(&options.name, &options.host, options.port, options.tls),
            profile: options.name.clone(),
            load,
            state: State::Off,
            refused: false,
        }
    }

    /// The game can move a connection to another server. That one must not
    /// receive this login.
    pub fn connected(&mut self, session: &Session, options: &Options, now: Instant) {
        let same = self.target == saved_login::target(&self.profile, &options.host, options.port, options.tls);
        self.state = if same && !self.refused {
            State::Greeting {
                since: now,
                revision: session.incoming_revision,
            }
        } else {
            State::Off
        };
    }

    /// Call while the session still knows whether typing was hidden.
    pub fn disconnected(&mut self, session: &Session, now: Instant) {
        if let State::Sent { at, typed, .. } = self.state {
            if session.remote_echo || (!typed && now.duration_since(at) < HANGUP) {
                self.refuse(session, HUNG_UP);
            }
        }
        self.state = State::Off;
    }

    /// The player typed. During the login this must not add to it. Afterwards the game may hang up
    /// because of what was typed, such as `quit`.
    pub fn cancel(&mut self, session: &Session) {
        match &mut self.state {
            State::Sent { typed, .. } => *typed |= !session.remote_echo,
            state => *state = State::Off,
        }
    }

    fn refuse(&mut self, session: &Session, reason: &str) {
        self.refused = true;
        self.state = State::Off;
        attempts::notice(
            session,
            &format!("{reason} Automatic login is off until you open this profile again.\n"),
        );
    }

    fn login(&mut self, session: &Session) -> Option<Login> {
        let problem = match (self.load)(&self.target) {
            Ok(Some(login)) if saved_login::valid(&login.name) && saved_login::valid(&login.password) => {
                return Some(login)
            }
            Ok(_) => "No login is saved for this profile and server.".into(),
            Err(error) => saved_login::failed("The saved login could not be read.", &error),
        };
        self.state = State::Off;
        self.refused = true;
        attempts::notice(session, &format!("{problem} Log in as usual.\n"));
        None
    }

    /// Returns how soon it must be called again without other events.
    pub fn tick(&mut self, session: &mut Session, now: Instant) -> Option<Duration> {
        let left = |since: Instant, limit: Duration| limit.saturating_sub(now.duration_since(since));
        match self.state {
            State::Off => None,
            State::Greeting { since, revision } => {
                if session.remote_echo {
                    // A password question without a name question is not ours.
                    self.state = State::Off;
                    return None;
                }
                if left(since, GREETING) > Duration::ZERO {
                    return Some(left(since, GREETING));
                }
                if !greeted(session, revision) {
                    return None;
                }
                let name = self.login(session)?.name;
                self.state = State::Named { since: now };
                let mut state = session.profile.automation.borrow_mut();
                state.outbox.push(Outgoing::Command(name.clone()));
                state.command_echoes.push(name);
                Some(PROMPT)
            }
            State::Named { since } => {
                if left(since, PROMPT).is_zero() {
                    self.state = State::Off;
                    return None;
                }
                if session.remote_echo {
                    self.state = State::Hidden {
                        named: since,
                        since: now,
                    };
                    return Some(SETTLE);
                }
                Some(left(since, PROMPT))
            }
            State::Hidden { named, since } => {
                if !session.remote_echo {
                    self.state = State::Named { since: named };
                    return Some(left(named, PROMPT));
                }
                if left(since, SETTLE) > Duration::ZERO {
                    return Some(left(since, SETTLE));
                }
                let login = self.login(session)?;
                self.state = State::Sent {
                    at: now,
                    shown: false,
                    typed: false,
                };
                if session.input(&login.password).is_err() {
                    self.state = State::Off;
                }
                None
            }
            State::Sent { at, shown, typed } => {
                if left(at, REFUSED).is_zero() {
                    // Hidden throughout: still at a password question.
                    if session.remote_echo {
                        self.refuse(session, ASKED_AGAIN);
                    } else {
                        self.state = State::Off;
                    }
                    return None;
                }
                if !session.remote_echo {
                    self.state = State::Sent { at, shown: true, typed };
                } else if shown {
                    self.refuse(session, ASKED_AGAIN);
                    return None;
                }
                Some(left(at, REFUSED))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{cell::Cell, rc::Rc};
    use zeroize::Zeroizing;

    const NAME: &str = "hero";
    const PASSWORD: &str = "s3cret-word";
    const MASK: &[u8] = &[255, 251, 1];
    const UNMASK: &[u8] = &[255, 252, 1];

    struct Game {
        home: tempfile::TempDir,
        session: Session,
        options: Options,
        login: AutoLogin,
        reads: Rc<Cell<usize>>,
        now: Instant,
    }

    impl Game {
        fn new(saved: bool) -> Self {
            let home = tempfile::tempdir().unwrap();
            let mut options = parse(["game.example", "4000", "--tls"].into_iter().map(OsString::from))
                .unwrap()
                .unwrap();
            options.home = home.path().to_owned();
            let relay = script_io::peers::Relay::new(false);
            let session = prepare(&options, &relay, None).unwrap().session;
            session
                .lua
                .load(
                    r#"sent = {}
                    registerAnonymousEventHandler("sysDataSendRequest", function(_, text) sent[#sent+1] = text end)"#,
                )
                .exec()
                .unwrap();
            let reads = Rc::new(Cell::new(0));
            let count = reads.clone();
            let login = AutoLogin::with(
                &options,
                Box::new(move |target| {
                    assert_eq!(target, saved_login::target("default", "game.example", 4000, true));
                    count.set(count.get() + 1);
                    Ok(saved.then(|| Login {
                        name: NAME.into(),
                        password: Zeroizing::new(PASSWORD.into()),
                    }))
                }),
            );
            let mut game = Self {
                home,
                session,
                options,
                login,
                reads,
                now: Instant::now(),
            };
            game.connect();
            game
        }

        fn connect(&mut self) {
            self.session
                .connect_with_transport(&self.options.host, self.options.port, mud_client::Transport::Tls);
            self.login.connected(&self.session, &self.options, self.now);
        }

        /// Everything sent to the game after the given time without events.
        fn after(&mut self, millis: u64) -> String {
            self.now += Duration::from_millis(millis);
            self.login.tick(&mut self.session, self.now);
            let sent = self.session.take_output();
            let text: Vec<u8> = sent
                .into_iter()
                .filter(|b| b.is_ascii_graphic() || *b == b'\n')
                .collect();
            String::from_utf8(text).unwrap()
        }

        fn receive(&mut self, bytes: &[u8]) -> String {
            self.session.receive(bytes).unwrap();
            self.after(0)
        }

        fn named() -> Self {
            let mut game = Self::new(true);
            game.receive(b"By what name are you known? ");
            assert_eq!(game.after(2000), "hero\n");
            game
        }

        fn logged_in() -> Self {
            let mut game = Self::named();
            game.receive(b"\r\nPassword: ");
            game.receive(MASK);
            assert_eq!(game.after(500), "s3cret-word\n");
            game
        }
    }

    #[tokio::test]
    async fn answers_each_question_once_and_only_when_it_is_asked() {
        let mut game = Game::new(true);
        // Nothing goes to a silent server.
        assert_eq!(game.after(5000), "");
        assert_eq!(game.reads.get(), 0);
        assert_eq!(game.receive(b"By what name are you known? "), "hero\n");
        assert_eq!(game.after(30_000), "");
        assert!(!game.receive(MASK).contains(PASSWORD));
        assert_eq!(game.after(499), "");
        assert_eq!(game.after(1), "s3cret-word\n");
        assert_eq!(game.after(500), "");
        game.receive(UNMASK);
        game.receive(b"\r\nWelcome back.\r\n");
        // A later password question, such as changing it, is the player's.
        game.after(31_000);
        assert!(!game.receive(MASK).contains(PASSWORD));
        assert_eq!(game.after(1000), "");
        assert!(!game.login.refused);
    }

    #[tokio::test]
    async fn scripts_and_scrollback_see_the_name_but_never_the_password() {
        let game = Game::logged_in();
        let sent: String = game.session.lua.load("return table.concat(sent, '|')").eval().unwrap();
        assert!(!sent.contains(PASSWORD), "{sent}");
        let shown = game
            .session
            .lua
            .load("return table.concat(getLines(0, getLineCount()), '|')");
        assert!(!shown.eval::<String>().unwrap().contains(PASSWORD));
        for entry in walk(game.home.path()) {
            assert!(!String::from_utf8_lossy(&fs::read(entry).unwrap()).contains(PASSWORD));
        }
    }

    fn walk(dir: &Path) -> Vec<PathBuf> {
        let mut found = Vec::new();
        for entry in fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                found.extend(walk(&path));
            } else {
                found.push(path);
            }
        }
        found
    }

    #[tokio::test]
    async fn a_prompt_without_masking_also_counts() {
        let mut game = Game::named();
        game.receive(b"\r\nPassword:\r\n");
        assert_eq!(game.after(500), "s3cret-word\n");
    }

    #[tokio::test]
    async fn a_briefly_hidden_field_gets_nothing() {
        let mut game = Game::named();
        game.receive(MASK);
        game.after(200);
        game.receive(UNMASK);
        assert_eq!(game.after(1000), "");
        assert_eq!(game.reads.get(), 1);
    }

    #[tokio::test]
    async fn the_player_and_an_early_password_question_stop_it() {
        let mut game = Game::new(true);
        game.receive(b"Name? ");
        game.login.cancel(&game.session);
        assert_eq!(game.after(5000), "");

        let mut game = Game::named();
        game.login.cancel(&game.session);
        game.receive(MASK);
        assert_eq!(game.after(5000), "");

        let mut game = Game::new(true);
        game.receive(b"Game password: ");
        game.receive(MASK);
        assert_eq!(game.after(5000), "");
        assert_eq!(game.reads.get(), 0);
    }

    #[tokio::test]
    async fn a_late_password_question_is_left_to_the_player() {
        let mut game = Game::named();
        game.after(60_000);
        game.receive(MASK);
        assert_eq!(game.after(1000), "");
    }

    #[tokio::test]
    async fn a_refused_login_is_not_repeated() {
        let mut game = Game::logged_in();
        game.receive(UNMASK);
        game.receive(MASK);
        assert_eq!(game.after(1000), "");
        assert!(game.session.take_display().contains(ASKED_AGAIN));
        game.login.disconnected(&game.session, game.now);
        game.session.disconnect();
        game.connect();
        game.receive(b"Name? ");
        assert_eq!(game.after(5000), "");
        assert_eq!(game.reads.get(), 2);
    }

    #[tokio::test]
    async fn being_hung_up_on_counts_as_refused_but_a_normal_session_logs_in_again() {
        for (played, refused) in [(9_000, true), (11_000, false)] {
            let mut game = Game::logged_in();
            game.receive(UNMASK);
            game.after(played);
            game.login.disconnected(&game.session, game.now);
            game.session.disconnect();
            game.connect();
            game.receive(b"Name? ");
            assert_eq!(game.after(2000), if refused { "" } else { "hero\n" });
        }
    }

    #[tokio::test]
    async fn leaving_by_a_typed_command_is_not_a_refusal() {
        // (typing hidden when the player types, what the next connection gets)
        for (hidden, sent) in [(false, "hero\n"), (true, "")] {
            let mut game = Game::logged_in();
            if !hidden {
                game.receive(UNMASK);
            }
            game.login.cancel(&game.session);
            // A few looks at the state later, the game hangs up.
            game.after(1000);
            game.receive(UNMASK);
            game.after(1000);
            game.login.disconnected(&game.session, game.now);
            game.session.disconnect();
            game.connect();
            game.receive(b"Name? ");
            assert_eq!(game.after(2000), sent, "hidden: {hidden}");
        }
    }

    #[tokio::test]
    async fn a_second_password_question_is_a_refusal_even_after_typing() {
        let mut game = Game::logged_in();
        game.receive(UNMASK);
        game.login.cancel(&game.session);
        game.receive(MASK);
        assert!(game.login.refused);
    }

    #[tokio::test]
    async fn another_server_never_gets_the_login() {
        for change in [
            (|options: &mut Options| options.host = "other.example".into()) as fn(&mut Options),
            |options| options.port = 4001,
            |options| options.tls = false,
        ] {
            let mut game = Game::new(true);
            game.session.disconnect();
            change(&mut game.options);
            game.connect();
            game.receive(b"Name? ");
            assert_eq!(game.after(5000), "");
            assert_eq!(game.reads.get(), 0);
        }
    }

    #[tokio::test]
    async fn a_login_read_at_the_start_is_used_again_and_so_is_its_problem() {
        let mut game = Game::new(true);
        let start = |game: &mut Game, loaded| {
            game.options.saved_login = true;
            game.options.loaded_login = Some(loaded);
            game.login = AutoLogin::new(&game.options).unwrap();
        };
        let found = Login {
            name: NAME.into(),
            password: Zeroizing::new(PASSWORD.into()),
        };
        start(&mut game, Ok(Some(found)));
        for _ in 0..2 {
            game.session.disconnect();
            game.connect();
            game.receive(b"Name? ");
            assert!(game.after(2000).contains(NAME));
        }
        start(
            &mut game,
            Err((io::ErrorKind::PermissionDenied, "It is locked.".into())),
        );
        game.session.disconnect();
        game.connect();
        game.receive(b"Name? ");
        assert_eq!(game.after(2000), "");
        let shown = game.session.take_display();
        assert!(shown.contains("The saved login could not be read."));
        assert_eq!(shown.contains("It is locked."), !cfg!(windows));
        assert_eq!(game.reads.get(), 0);
    }

    #[test]
    fn an_app_can_hand_over_a_login_as_one_line() {
        let mut input = &b"{\"name\":\"Ada\",\"password\":\"p\\\"\\u00e9\"}\nrest"[..];
        let login = piped(&mut input).unwrap().unwrap();
        assert_eq!((&*login.name, &**login.password), ("Ada", "p\"\u{e9}"));
        // The answers to later questions use the same input.
        assert_eq!(input, b"rest");
        for nothing in [&b""[..], b"\n"] {
            assert!(piped(nothing).unwrap().is_none());
        }
        let problem = |line: &[u8]| piped(line).err().unwrap().1;
        assert_eq!(problem(b"{\"problem\":\"The key is gone.\"}\n"), "The key is gone.");
        for wrong in [&b"{\"name\":\"Ada\"}\n"[..], b"hunter2\n", &[b'x'; 9000]] {
            assert_eq!(problem(wrong), "The app sent something else.");
        }
    }

    #[tokio::test]
    async fn a_missing_login_is_explained_once() {
        let mut game = Game::new(false);
        game.receive(b"Name? ");
        assert_eq!(game.after(2000), "");
        assert!(game.session.take_display().contains("No login is saved"));
        assert_eq!(game.after(2000), "");
        assert_eq!(game.reads.get(), 1);
    }

    #[tokio::test]
    async fn the_flag_is_only_for_direct_game_connections() {
        let accepted = |extra: &[&str]| {
            parse(
                ["game.example", "4000", "--saved-login"]
                    .iter()
                    .chain(extra)
                    .map(OsString::from),
            )
            .is_ok()
        };
        assert_eq!(accepted(&[]), saved_login::SUPPORTED);
        assert_eq!(accepted(&["--tls"]), saved_login::SUPPORTED);
        assert!(!accepted(&["--ssh", "guest"]));
    }
}
