//! TCP attempts share one retry schedule until a user request or a successful connection.
//! Among failed handshakes, only transient TLS failures are retried automatically.
use super::*;
use crate::passkey_site::Site;
use mud_lua::automation::wire::{ConnectionRequest, RetryLimit};
use startup_idle::{Redial, Wake};

pub(super) fn notice(session: &Session, message: &str) {
    print(&session.profile.windows, message);
}

/// For callbacks from Lua, which have no session.
pub(super) fn print(windows: &mud_lua::console::SharedWindows, message: &str) {
    let mut w = windows.borrow_mut();
    w.main.echo(message);
    if let Some(output) = &mut w.terminal_echo {
        output.push_str(message);
    }
}

/// Says how to connect again. Only windows have menu keys, not the terminal.
pub(super) fn idle_notice(session: &Session, input: Option<&Input>, can_dial: bool) {
    let key = match input {
        Some(Input::Web(_)) if can_dial => crate::display::reconnect_key(session),
        _ => None,
    };
    let message = match key {
        _ if !can_dial => "Disconnected. Restart the profile to authenticate again.\n".into(),
        Some(key) => format!("Disconnected. Type /reconnect or press {key} to try again.\n"),
        None => "Disconnected. Type /reconnect to try again.\n".to_owned(),
    };
    notice(session, &message);
}

pub(super) fn show_refusal(session: &Session) -> bool {
    let mut state = session.profile.automation.borrow_mut();
    if state.wire.retry_limit != RetryLimit::Declined {
        return false;
    }
    state.wire.retry_limit = RetryLimit::Exhausted;
    drop(state);
    notice(
        session,
        "Retry limit exhausted. Automatic connection request declined.\n",
    );
    true
}

/// The question is only asked when a game is opened, never while scripts run.
fn refused_certificate(error: &(dyn Error + 'static)) -> Option<String> {
    #[cfg(not(target_os = "emscripten"))]
    if let Some(refused) = error.downcast_ref::<crate::certificates::Refused>() {
        let mut text = format!("{refused}\n");
        if refused.can_be_trusted() {
            text.push_str(&format!(
                "To decide whether to trust it, open {} as a game.\n",
                refused.address
            ));
        }
        return Some(text);
    }
    let _ = error;
    None
}

/// What the page shows about a connection being retried. Published on its own,
/// not as console text, so that neither the game nor a script can write it.
#[derive(Clone, Copy, serde::Serialize)]
pub(super) struct Retry {
    /// This retry and how many there are, or 0 when the player asked for it.
    attempt: usize,
    of: usize,
    seconds: u64,
    /// When the wait ends, in Unix milliseconds, or nothing while connecting.
    at: Option<u64>,
}

pub(super) fn show_retry(session: &Session, retry: Option<Retry>) {
    match retry {
        Some(retry) => drop(session.lua.set_app_data(retry)),
        None => drop(session.lua.remove_app_data::<Retry>()),
    }
}

/// The wait is over and the attempt starts.
pub(super) fn show_dialing(session: &Session, wake: &Wake) {
    let waited = session.lua.app_data_ref::<Retry>().map(|retry| *retry);
    let retry = match wake {
        Wake::Due => waited.map(|retry| Retry { at: None, ..retry }),
        Wake::Manual => Some(Retry {
            attempt: 0,
            of: 0,
            seconds: 0,
            at: None,
        }),
        _ => return,
    };
    show_retry(session, retry);
}

/// Seconds before the first three attempts. A script that asks for one need not wait as long as a
/// game that went down.
pub(super) const fn first_waits(reconnect: bool) -> [u64; 3] {
    if reconnect {
        [5; 3]
    } else {
        [1, 2, 4]
    }
}

/// Seconds between the later attempts of a player's own `--reconnect`: about
/// 15 minutes, long enough for a game to restart.
pub(super) const LATER: &[u64] = &{
    let mut waits = [30; 31];
    waits[0] = 8;
    waits[1] = 15;
    waits
};

enum Outcome {
    Close,
    Cancel,
    Retry,
    Finished(io::Result<Result<transport::Connection>>),
}

// A cancelled lookup or TCP connect has no failure event. Drop its future
// before starting a replacement so the old socket can never be adopted.
async fn pending(
    session: &mut Session,
    input: Option<&mut Input>,
    redial: Redial,
    dial: impl std::future::Future<Output = io::Result<Result<transport::Connection>>>,
) -> io::Result<Outcome> {
    let controls = destinations::control(session);
    let (notes, mut asked) = mpsc::unbounded_channel();
    let network = async {
        match input {
            Some(input) => offline(input, notes, dial).await,
            None => Ok(Offline::Done(dial.await)),
        }
    };
    tokio::pin!(network);
    loop {
        let delay = session
            .profile
            .automation
            .borrow()
            .next_timer_in()
            .unwrap_or(Duration::from_secs(60));
        session.at_rest();
        tokio::select! {
            biased;
            result=&mut network=>return Ok(match result? {
                Offline::Done(result)=>Outcome::Finished(result),
                Offline::Closed=>Outcome::Close,
                Offline::Stopped=>{
                    startup_idle::cancel_pending(session);
                    Outcome::Cancel
                }
            }),
            Some(command)=asked.recv()=>{
                if let Command::Notepad{request,reply}=command {
                    if !reply.is_closed() { let _ = reply.send(request.run(session)); }
                }
            }
            _=sleep(delay)=>{
                session.take_stop();
                session.tick();
                session.take_output();
                if controls.borrow().closing(){return Ok(Outcome::Close);}
                let request=session.profile.automation.borrow_mut().wire.request.take();
                if request==Some(ConnectionRequest::Disconnect){
                    startup_idle::cancel_pending(session);
                    return Ok(Outcome::Cancel);
                }
                if redial!=Redial::Any{controls.borrow_mut().cancel_switch();}
                else if request==Some(ConnectionRequest::Reconnect)||controls.borrow().switching(){return Ok(Outcome::Retry);}
            }
        }
    }
}

pub(super) async fn passkey_connection(options: &Options, site: &Site) -> Result<transport::Connection> {
    let stream = passkey::connect(site, options.tls_ca()).await?;
    Ok((Box::new(stream), mud_client::Transport::Tls))
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Start {
    Initial,
    Retry,
    Idle,
}

/// Console input and the retry budget, kept across connections.
pub(super) struct Console {
    pub input: Option<Input>,
    pub art: Option<art::Art>,
    pub delays: [u64; 3],
    /// Used after `delays` when a window or terminal was opened with `--reconnect`.
    pub later: &'static [u64],
    pub used: usize,
}

impl Console {
    // A short connection can be an immediate rejection. It must not
    // replenish retries for a login script or for --reconnect.
    // A game that keeps sending unreadable data must not be dialled for ever.
    pub(super) fn finished_connection(&mut self, duration: Duration, unreadable: bool) {
        if duration >= Duration::from_secs(if unreadable { 60 } else { 5 }) {
            self.used = 0;
        }
    }

    pub(super) fn interactive(&self, options: &Options) -> bool {
        if options.web {
            return true;
        }
        #[cfg(any(unix, windows))]
        match &self.input {
            Some(Input::Interactive(_)) => return true,
            None => return terminal::editor::Editor::available(),
            _ => {}
        }
        false
    }
    pub async fn open(&mut self, session: &Session, options: &Options, cancelled: bool) -> io::Result<bool> {
        if self.input.is_none() {
            let home = session
                .lua
                .app_data_ref::<ProfileHome>()
                .expect("profile home")
                .0
                .clone();
            self.input = startup_idle::open(
                options.web,
                options.no_browser,
                home,
                self.art.take().expect("unopened console"),
                cancelled,
                options.interrupt.clone(),
            )
            .await?;
        }
        Ok(self.input.is_some())
    }

    // The first refusal precedes the editor and bridge. Print the fixed notice
    // directly then, and also retain it in the profile's scrollback.
    fn failed(
        &self,
        session: &mut Session,
        options: &Options,
        exhausted: bool,
        quiet: bool,
        error: &io::Error,
    ) -> io::Result<(Option<ConnectionRequest>, bool)> {
        {
            let mut state = session.profile.automation.borrow_mut();
            state.wire.request = None;
            state.wire.startup_connect = true;
            if exhausted {
                state.wire.retry_limit = RetryLimit::Exhausted;
            }
        }
        // Only this computer's own words about the proxy, never the proxy's.
        let message = match options.proxy {
            Some(_) => format!("Unable to connect\n{error}\n"),
            None => "Unable to connect\n".to_owned(),
        };
        if quiet && !exhausted {
            // The last notice already says that Mist keeps trying.
        } else if self.input.is_some() {
            notice(session, &message);
        } else {
            session.profile.windows.borrow_mut().main.echo(&message);
            if options.web {
                eprint!("{message}");
            } else {
                let mut out = io::stdout().lock();
                out.write_all(message.as_bytes())?;
                out.flush()?;
            }
        }
        self.notify_failure(session)
    }

    fn notify_failure(&self, session: &mut Session) -> io::Result<(Option<ConnectionRequest>, bool)> {
        mud_lua::automation::raise_event(
            &session.lua,
            &session.profile.automation,
            "sysDisconnectionEvent",
            &mlua::MultiValue::new(),
        );
        let declined = show_refusal(session);
        if let Some(input) = &self.input {
            display(session, input)?;
            if let Input::Web(ui) = input {
                screen::publish(
                    ui,
                    &mut links::Links::default(),
                    session,
                    &walking::Walk::default(),
                    &serde_json::Value::Null,
                );
            }
        }
        Ok((session.profile.automation.borrow_mut().wire.request.take(), declined))
    }

    pub async fn dial(
        &mut self,
        session: &mut Session,
        options: &mut Options,
        downloads: &mut downloads::Downloads,
        scripts: &mut script_io::ScriptIo,
        start: Start,
    ) -> Result<Option<transport::Connection>> {
        let controls = destinations::control(session);

        // Only the browser can confirm a specific current offer.
        let confirmed = controls.borrow().confirmed_switch();
        if confirmed {
            self.used = 0;
        }
        let mut delayed = start == Start::Retry && !confirmed;
        let mut last_error: Option<Box<dyn Error>> = None;
        let interactive = self.interactive(options);
        let redial = Redial::of(options);
        let can_dial = redial == Redial::Any;
        let mut keep_idle = !delayed && self.input.is_some() && interactive;
        let mut auto = confirmed || delayed || (keep_idle && options.reconnect);
        let mut idle = start == Start::Idle;
        let patient = interactive && options.reconnect;
        let mut waits = self.delays.to_vec();
        if patient {
            waits.extend(self.later);
        }
        let limit = waits.len();
        // Once the waits stop growing, one notice covers all that remain.
        let mut quiet = false;
        {
            let mut state = session.profile.automation.borrow_mut();
            state.wire.request = None;
            state.wire.startup_connect = true;
            state.wire.retry_limit = RetryLimit::Available;
        }
        loop {
            if idle || delayed {
                self.open(session, options, false).await?;
                show_retry(session, None);
                let input = self.input.as_mut().expect("live input");
                let deadline = if idle {
                    idle_notice(session, Some(&*input), redial != Redial::No);
                    None
                } else {
                    let Some(seconds) = waits.get(self.used).copied() else {
                        controls.borrow_mut().cancel_switch();
                        session.profile.automation.borrow_mut().wire.retry_limit = RetryLimit::Declined;
                        show_refusal(session);
                        if !interactive {
                            return Err("retry limit exhausted".into());
                        }
                        idle = true;
                        continue;
                    };
                    self.used += 1;
                    // Cancellation during this wait must not restore the slot.
                    if self.used == limit {
                        session.profile.automation.borrow_mut().wire.retry_limit = RetryLimit::Exhausted;
                    }
                    attention::retrying(session, true);
                    let at = attention::now() + seconds * 1000;
                    show_retry(
                        session,
                        Some(Retry {
                            attempt: self.used,
                            of: limit,
                            seconds,
                            at: Some(at),
                        }),
                    );
                    if !interactive {
                        eprintln!("Reconnecting in {seconds}s. Type /reconnect to try now.");
                    } else if !quiet {
                        quiet = self.used > self.delays.len() && waits.get(self.used) == Some(&seconds);
                        let text = if quiet {
                            let minutes = waits[self.used - 1..].iter().sum::<u64>().div_ceil(60);
                            format!("Trying again every {seconds} seconds for up to {minutes} minutes. Type /reconnect to try now.\n")
                        } else {
                            format!("Reconnecting in {seconds}s. Type /reconnect to try now.\n")
                        };
                        notice(session, &text);
                    }
                    Some(Instant::now() + Duration::from_secs(seconds))
                };
                match startup_idle::wait(session, input, downloads, scripts, redial, deadline).await? {
                    Wake::Close => {
                        if !interactive && input.is_closed() {
                            if let Some(error) = last_error {
                                return Err(error);
                            }
                        }
                        return Ok(None);
                    }
                    Wake::Stop if interactive => {
                        keep_idle = true;
                        idle = true;
                        continue;
                    }
                    Wake::Stop => return Ok(None),
                    Wake::Manual => {
                        last_error = None;
                        self.used = 0;
                        attention::retrying(session, false);
                        quiet = false;
                        session.profile.automation.borrow_mut().wire.retry_limit = RetryLimit::Available;
                        keep_idle = interactive;
                        auto = options.reconnect;
                    }
                    Wake::Script => {
                        // A cancelled switch cannot authorize retries for a later script.
                        auto = options.reconnect;
                        idle = false;
                        delayed = true;
                        continue;
                    }
                    Wake::Due => {}
                }
            }
            let launched = (options.host.clone(), options.port, options.tls);
            if options.passkey.is_some() {
                // The gateway only leads to one game.
                controls.borrow_mut().cancel_switch();
                notice(session, "Sign in with your passkey in the browser.\n");
            } else if options.oidc.is_some() {
                // The file only describes one game.
                controls.borrow_mut().cancel_switch();
                notice(session, "Sign in with the browser.\n");
            } else {
                controls.borrow_mut().apply(session, options);
            }
            // Keep servicing timers until authentication is complete. Cancelling the
            // attempt drops both the negotiation future and the underlying socket.
            // A startup script may have chosen another server since the first attempt.
            let early = options
                .ssh_session
                .early
                .take()
                .filter(|_| launched == (options.host.clone(), options.port, options.tls));
            let prompts = transport::Prompts::for_session(self.input.is_some(), options.reconnect);
            let attempt = async {
                if let Some(site) = &options.passkey {
                    return Ok(passkey_connection(options, site).await);
                }
                if options.oidc.is_some() {
                    return Ok(crate::oidc::connect(options).await);
                }
                if let Some(result) = early {
                    return result;
                }
                let tcp = transport::dial(options).await?;
                Ok(transport::negotiate(tcp, options, prompts).await)
            };
            let error = match pending(session, self.input.as_mut(), redial, attempt).await? {
                Outcome::Close => {
                    if !interactive {
                        if let Some(error) = last_error {
                            return Err(error);
                        }
                    }
                    return Ok(None);
                }
                Outcome::Cancel if interactive => {
                    keep_idle = true;
                    idle = true;
                    continue;
                }
                Outcome::Cancel => return Ok(None),
                Outcome::Retry => {
                    delayed = true;
                    idle = false;
                    continue;
                }
                Outcome::Finished(Ok(Ok(connection))) => {
                    show_refusal(session);
                    show_retry(session, None);
                    crate::offers::peer(session, options.ssh_session.peer.get());
                    session.profile.automation.borrow_mut().wire.retry_limit = RetryLimit::Available;
                    return Ok(Some(connection));
                }
                Outcome::Finished(Ok(Err(error))) => {
                    let transient =
                        options.tls && !options.signs_in_with_browser() && transport::transient_tls(error.as_ref());
                    if options.signs_in_with_browser() {
                        // Always one of the fixed texts in passkey_error or oidc_error.
                        notice(session, &format!("{error}\n"));
                    } else if let Some(text) = refused_certificate(error.as_ref()).filter(|_| interactive) {
                        notice(session, &text);
                    } else if interactive && !(transient && quiet && self.used < limit) {
                        notice(
                            session,
                            if transient {
                                "TLS handshake failed. The connection was interrupted.\n"
                            } else if options.tls {
                                "TLS handshake failed. Check the certificate and TLS settings.\n"
                            } else {
                                "SSH handshake failed. Check the connection, host key and login settings.\n"
                            },
                        );
                    }
                    if !transient {
                        session.profile.automation.borrow_mut().wire.retry_limit = RetryLimit::Rejected;
                    }
                    let (request, _) = self.notify_failure(session)?;
                    if controls.borrow().closing() {
                        return Ok(None);
                    }
                    let stopped = request == Some(ConnectionRequest::Disconnect);
                    let explicit = request == Some(ConnectionRequest::Reconnect) || controls.borrow().switching();
                    if transient
                        && !stopped
                        && self.used < limit
                        && (explicit || (options.reconnect && (auto || !interactive)))
                    {
                        if !interactive {
                            eprintln!("TLS handshake failed. The connection was interrupted.");
                        }
                        last_error = Some(error);
                        auto = options.reconnect;
                        delayed = true;
                        idle = false;
                        continue;
                    }
                    controls.borrow_mut().cancel_switch();
                    if !interactive {
                        return Err(error);
                    }
                    keep_idle = true;
                    idle = true;
                    continue;
                }
                Outcome::Finished(Err(error)) => error,
            };
            let (request, declined) = self.failed(session, options, self.used == limit, quiet, &error)?;
            if controls.borrow().closing() {
                return Ok(None);
            }
            if self.input.as_ref().is_some_and(Input::is_closed) {
                return if interactive { Ok(None) } else { Err(error.into()) };
            }
            let stopped = request == Some(ConnectionRequest::Disconnect);
            if stopped {
                controls.borrow_mut().cancel_switch();
            }
            let explicit = request == Some(ConnectionRequest::Reconnect) || controls.borrow().switching();
            if !stopped && can_dial && self.used < limit && (explicit || auto) {
                last_error = Some(error.into());
                delayed = true;
                idle = false;
            } else if interactive && (keep_idle || stopped || declined || self.used == limit) {
                controls.borrow_mut().cancel_switch();
                keep_idle = true;
                idle = true;
            } else if stopped && start == Start::Retry {
                return Ok(None);
            } else {
                return Err(error.into());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn local(port: u16, home: &Path, args: &[&str]) -> Options {
        let mut opts = crate::parse(
            ["127.0.0.1", &port.to_string()]
                .into_iter()
                .chain(args.iter().copied())
                .map(OsString::from),
        )
        .unwrap()
        .unwrap();
        opts.home = home.to_owned();
        opts
    }

    #[tokio::test]
    async fn typed_reconnect_interrupts_a_wait_and_restores_all_three_retries() {
        let socket = tokio::net::TcpSocket::new_v4().unwrap();
        socket.bind("127.0.0.1:0".parse().unwrap()).unwrap();
        let home = tempfile::tempdir().unwrap();
        let mut opts = local(socket.local_addr().unwrap().port(), home.path(), &["--reconnect"]);
        let relay = script_io::peers::Relay::new(false);
        let mut game = prepare(&opts, &relay, None).unwrap();
        game.session
            .lua
            .load(
                "failures=0; registerAnonymousEventHandler('sysDisconnectionEvent',function() failures=failures+1 end)",
            )
            .exec()
            .unwrap();
        let (tx, rx) = mpsc::channel(2);
        tx.send(Ok("/reconnect".to_string())).await.unwrap();
        let mut console = Console {
            input: Some(Input::Terminal(rx)),
            art: None,
            used: 0,
            delays: [1, 0, 0],
            later: &[],
        };
        let dial = console.dial(
            &mut game.session,
            &mut opts,
            &mut game.downloads,
            &mut game.scripts,
            crate::attempts::Start::Retry,
        );
        assert!(timeout(Duration::from_secs(20), dial).await.unwrap().is_err());
        assert_eq!(game.session.lua.globals().get::<i32>("failures").unwrap(), 4);
    }

    /// A game that restarts is away for minutes, not the seconds that
    /// the first three waits cover.
    #[tokio::test]
    async fn a_window_opened_with_reconnect_keeps_trying_for_minutes() {
        let total: u64 = first_waits(true).iter().chain(LATER).sum();
        assert!((900..1000).contains(&total), "{total}");
        assert_eq!(LATER.iter().max(), Some(&30));
        assert_eq!((first_waits(true), first_waits(false)), ([5; 3], [1, 2, 4]));

        for (flags, tries, notices) in [
            (&["--web", "--no-browser", "--reconnect"][..], 8, 1),
            (&["--web", "--no-browser"], 4, 0),
            (&["--reconnect"], 4, 0),
        ] {
            let socket = tokio::net::TcpSocket::new_v4().unwrap();
            socket.bind("127.0.0.1:0".parse().unwrap()).unwrap();
            let home = tempfile::tempdir().unwrap();
            let mut opts = local(socket.local_addr().unwrap().port(), home.path(), flags);
            let relay = script_io::peers::Relay::new(false);
            let mut game = prepare(&opts, &relay, None).unwrap();
            game.session
                .lua
                .load(format!(
                    r#"failures=0
                registerAnonymousEventHandler("sysDisconnectionEvent",function()
                    failures=failures+1
                    if failures=={} then tempTimer(0.5,function() closeProfile() end) end
                end)"#,
                    tries - 1
                ))
                .exec()
                .unwrap();
            let (_tx, rx) = mpsc::channel(1);
            let mut console = Console {
                input: Some(Input::Terminal(rx)),
                art: None,
                used: 0,
                delays: [0; 3],
                later: &[0, 0, 0, 0],
            };
            let dial = console.dial(
                &mut game.session,
                &mut opts,
                &mut game.downloads,
                &mut game.scripts,
                Start::Retry,
            );
            // Windows takes two seconds to refuse each local connection.
            let _ = timeout(Duration::from_secs(60), dial).await.unwrap();
            // The count starts at a drop, so the first wait precedes any failure.
            assert_eq!(
                game.session.lua.globals().get::<usize>("failures").unwrap(),
                tries - 1,
                "{flags:?}"
            );
            let shown = game.session.profile.windows.borrow().main.lines(0, 100).join("\n");
            assert_eq!(shown.matches("Trying again every").count(), notices, "{shown}");
            // One line while it is quiet, and the last failure.
            if notices == 1 {
                assert_eq!(shown.matches("Unable to connect").count(), 4, "{shown}");
                assert!(shown.contains("Type /reconnect to try again."), "{shown}");
            }
        }
    }

    #[test]
    fn unreadable_data_refills_the_retries_later_than_a_plain_drop() {
        let mut console = Console {
            input: None,
            art: None,
            delays: [0; 3],
            later: &[],
            used: 2,
        };
        console.finished_connection(Duration::from_secs(30), true);
        assert_eq!(console.used, 2);
        console.finished_connection(Duration::from_secs(60), true);
        assert_eq!(console.used, 0);
        console.used = 2;
        console.finished_connection(Duration::from_secs(5), false);
        assert_eq!(console.used, 0);
    }

    #[tokio::test]
    async fn stopping_the_last_wait_does_not_grant_scripts_another_retry() {
        let socket = tokio::net::TcpSocket::new_v4().unwrap();
        socket.bind("127.0.0.1:0".parse().unwrap()).unwrap();
        let home = tempfile::tempdir().unwrap();
        let mut opts = local(
            socket.local_addr().unwrap().port(),
            home.path(),
            &["--web", "--no-browser"],
        );
        let relay = script_io::peers::Relay::new(false);
        let mut game = prepare(&opts, &relay, None).unwrap();
        game.session
            .lua
            .load(
                r#"
            failures=0
            registerAnonymousEventHandler("sysDisconnectionEvent",function()
                failures=failures+1
                reconnect()
                if failures==3 then
                    tempTimer(0.02,function()
                        disconnect()
                        tempTimer(0.02,function()
                            local ok,why=reconnect()
                            blocked=not ok and why:find("exhausted")~=nil
                            tempTimer(0.05,function() closeProfile() end)
                        end)
                    end)
                end
            end)
        "#,
            )
            .exec()
            .unwrap();
        let mut console = Console {
            input: None,
            art: Some(game.art),
            used: 0,
            delays: [0, 0, 30],
            later: &[],
        };
        console.open(&game.session, &opts, true).await.unwrap();
        let dial = console.dial(
            &mut game.session,
            &mut opts,
            &mut game.downloads,
            &mut game.scripts,
            crate::attempts::Start::Initial,
        );
        assert!(timeout(Duration::from_secs(20), dial).await.unwrap().unwrap().is_none());
        game.session.lua.load("assert(failures==3 and blocked)").exec().unwrap();
    }

    #[tokio::test]
    async fn stopped_first_refusal_returns_to_web_idle() {
        let socket = tokio::net::TcpSocket::new_v4().unwrap();
        socket.bind("127.0.0.1:0".parse().unwrap()).unwrap();
        let home = tempfile::tempdir().unwrap();
        let mut opts = local(
            socket.local_addr().unwrap().port(),
            home.path(),
            &["--web", "--no-browser"],
        );
        let relay = script_io::peers::Relay::new(false);
        let mut game = prepare(&opts, &relay, None).unwrap();
        game.session
            .lua
            .load(
                r#"
            registerAnonymousEventHandler("sysDisconnectionEvent",function()
                disconnect()
                tempTimer(0.02,function() idle=true; closeProfile() end)
            end)
        "#,
            )
            .exec()
            .unwrap();
        let mut console = Console {
            input: None,
            art: Some(game.art),
            used: 0,
            delays: [0; 3],
            later: &[],
        };
        let dial = console.dial(
            &mut game.session,
            &mut opts,
            &mut game.downloads,
            &mut game.scripts,
            crate::attempts::Start::Initial,
        );
        assert!(timeout(Duration::from_secs(4), dial).await.unwrap().unwrap().is_none());
        game.session.lua.load("assert(idle)").exec().unwrap();
        assert!(matches!(console.input, Some(Input::Web(_))));
    }
    #[tokio::test]
    async fn notes_are_kept_while_a_dial_is_in_flight() {
        let home = tempfile::tempdir().unwrap();
        let opts = local(23, home.path(), &["--web", "--no-browser"]);
        let relay = script_io::peers::Relay::new(false);
        let mut game = prepare(&opts, &relay, None).unwrap();
        let interrupt = game.session.profile.automation.borrow().interrupt.clone();
        let mut bridge = bridge::start(game.art, true, home.path().into(), interrupt)
            .await
            .unwrap();
        let (tx, rx) = mpsc::channel(4);
        bridge.input = rx;
        let mut input = Input::Web(bridge);
        let player = async {
            let mut answers = Vec::new();
            for request in [
                serde_json::json!({"do":"new","name":"Shop","text":"Sells rope"}),
                serde_json::json!({"do":"list"}),
            ] {
                let (reply, answer) = tokio::sync::oneshot::channel();
                let request = serde_json::from_value(request).unwrap();
                assert!(tx.send(Command::Notepad { request, reply }).await.is_ok());
                answers.push(answer.await.expect("an answer before the dial ends").unwrap());
            }
            assert!(tx.send(Command::Quit).await.is_ok());
            answers
        };
        let dial = pending(&mut game.session, Some(&mut input), Redial::Any, std::future::pending());
        let (outcome, answers) = timeout(Duration::from_secs(5), async { tokio::join!(dial, player) })
            .await
            .unwrap();
        assert!(matches!(outcome.unwrap(), Outcome::Close));
        assert_eq!(answers[1]["notes"][1]["name"], "Shop");
        let id = answers[0]["opened"].as_str().unwrap();
        assert_eq!(std::fs::read_to_string(home.path().join(id)).unwrap(), "Sells rope");
    }

    #[tokio::test]
    async fn cancelling_an_in_flight_dial_drops_it_without_a_failure_event() {
        let home = tempfile::tempdir().unwrap();
        let opts = local(23, home.path(), &[]);
        let relay = script_io::peers::Relay::new(false);
        let mut game = prepare(&opts, &relay, None).unwrap();
        let s = &mut game.session;
        s.lua
            .load(
                r#"
            registerAnonymousEventHandler("sysDisconnectionEvent",function() failure=true end)
            tempTimer(0.02,function() cancelled=true; disconnect() end)
        "#,
            )
            .exec()
            .unwrap();
        let polled = std::cell::Cell::new(false);
        let connect = async {
            polled.set(true);
            std::future::pending().await
        };
        let outcome = timeout(Duration::from_secs(3), pending(s, None, Redial::Any, connect))
            .await
            .unwrap()
            .unwrap();
        assert!(polled.get() && matches!(outcome, Outcome::Cancel));
        s.lua.load("assert(cancelled and not failure)").exec().unwrap();
        assert!(!s.take_display().contains("Unable to connect"));
    }
    #[tokio::test]
    async fn only_the_player_can_open_the_browser_again() {
        for args in [
            &["tsunami.thebigwave.net", "8023", "--tsunami-passkey"][..],
            &["game.example", "4000", "--passkey", "https://sign.example/"],
        ] {
            sign_in_again(args).await;
        }
    }

    async fn sign_in_again(args: &[&str]) {
        let home = tempfile::tempdir().unwrap();
        // Automatic retries must not open it either.
        let args = args.iter().chain(&["--tls", "--reconnect", "--web", "--no-browser"]);
        let mut opts = parse(args.map(OsString::from)).unwrap().unwrap();
        let chosen = |o: &Options| (o.host.clone(), o.port, o.tls, o.passkey.as_ref().unwrap().socket());
        let before = chosen(&opts);
        opts.home = home.path().to_owned();
        let relay = script_io::peers::Relay::new(false);
        let mut game = prepare(&opts, &relay, None).unwrap();
        // Asks before, during and after a sign-in that is then refused.
        game.session
            .lua
            .load(
                r#"asked=0
                function again() asked=asked+1; connectToServer("other.invalid",5001); reconnect(); tempTimer(0.05,again) end
                tempTimer(0.05,again)
                registerAnonymousEventHandler("sysDisconnectionEvent",function() failed=(failed or 0)+1; reconnect() end)"#,
            )
            .exec()
            .unwrap();
        let mut console = Console {
            input: None,
            art: Some(game.art),
            used: 0,
            delays: [0; 3],
            later: &[],
        };
        console.open(&game.session, &opts, true).await.unwrap();
        let (tx, rx) = mpsc::channel(4);
        let Some(Input::Web(ui)) = &mut console.input else {
            unreachable!()
        };
        ui.input = rx;
        let left = || passkey::FAKE.with_borrow(Vec::len);
        passkey::FAKE.with_borrow_mut(|fake| {
            fake.push(Err("Passkey sign-in: refused for a test."));
            fake.push(Ok(tokio::io::duplex(64).0));
        });
        let dial = console.dial(
            &mut game.session,
            &mut opts,
            &mut game.downloads,
            &mut game.scripts,
            Start::Idle,
        );
        let player = async {
            sleep(Duration::from_millis(400)).await;
            assert_eq!(left(), 2, "a script opened the browser");
            tx.send(Command::StartupReconnect).await.unwrap();
            sleep(Duration::from_millis(400)).await;
            assert_eq!(left(), 1, "a refusal must wait for the player");
            tx.send(Command::StartupReconnect).await.unwrap();
        };
        let (result, ()) = timeout(Duration::from_secs(10), async { tokio::join!(dial, player) })
            .await
            .unwrap();
        assert!(matches!(result.unwrap(), Some((_, mud_client::Transport::Tls))));
        assert_eq!(chosen(&opts), before, "a script changed the destination");
        game.session.lua.load("assert(asked>5 and failed==1)").exec().unwrap();
        let shown: String = game
            .session
            .lua
            .load("return table.concat(getLines(0,getLineCount()),'|')")
            .eval()
            .unwrap();
        assert!(shown.contains("Passkey sign-in: refused for a test."), "{shown}");
    }

    #[tokio::test]
    async fn only_the_player_can_repeat_an_openid_sign_in() {
        let home = tempfile::tempdir().unwrap();
        let file = home.path().join("oidc.json");
        std::fs::write(
            &file,
            r#"{"host":"game.example","port":4000,"issuer":"https://id.example","client_id":"mist","scopes":[],
                "exchange":"https://game.example/"}"#,
        )
        .unwrap();
        let file = file.to_str().unwrap();
        let mut args = vec!["game.example", "4000", "--tls", "--oidc", file];
        args.extend(["--reconnect", "--web", "--no-browser"]);
        let mut opts = parse(args.into_iter().map(OsString::from)).unwrap().unwrap();
        opts.home = home.path().to_owned();
        let relay = script_io::peers::Relay::new(false);
        let mut game = prepare(&opts, &relay, None).unwrap();
        game.session
            .lua
            .load(
                r#"asked=0
                function again() asked=asked+1; reconnect(); connectToServer("other.example",1); tempTimer(0.05,again) end
                tempTimer(0.05,again)"#,
            )
            .exec()
            .unwrap();
        let mut console = Console {
            input: None,
            art: Some(game.art),
            used: 0,
            delays: [0; 3],
            later: &[],
        };
        console.open(&game.session, &opts, true).await.unwrap();
        let (tx, rx) = mpsc::channel(4);
        let Some(Input::Web(ui)) = &mut console.input else {
            unreachable!()
        };
        ui.input = rx;
        let fake = &crate::oidc::FAKE;
        fake.with_borrow_mut(|fake| fake.extend([Err("refused for a test"), Ok(tokio::io::duplex(64).0)]));
        let dial = console.dial(
            &mut game.session,
            &mut opts,
            &mut game.downloads,
            &mut game.scripts,
            Start::Idle,
        );
        let player = async {
            for left in [2, 1] {
                sleep(Duration::from_millis(400)).await;
                assert_eq!(fake.with_borrow(Vec::len), left, "a script opened the browser");
                tx.send(Command::StartupReconnect).await.unwrap();
            }
        };
        let (result, ()) = timeout(Duration::from_secs(10), async { tokio::join!(dial, player) })
            .await
            .unwrap();
        assert!(matches!(result.unwrap(), Some((_, mud_client::Transport::Tls))));
        game.session.lua.load("assert(asked>5)").exec().unwrap();
        assert_eq!((opts.host.as_str(), opts.port), ("game.example", 4000));
    }

    #[tokio::test]
    async fn a_script_cannot_restart_a_pending_browser_sign_in() {
        for (redial, restarted) in [(Redial::Player, false), (Redial::Any, true)] {
            let home = tempfile::tempdir().unwrap();
            let opts = local(23, home.path(), &[]);
            let relay = script_io::peers::Relay::new(false);
            let mut game = prepare(&opts, &relay, None).unwrap();
            let s = &mut game.session;
            s.lua.load("tempTimer(0.02,function() reconnect() end)").exec().unwrap();
            let sign_in = async {
                sleep(Duration::from_millis(300)).await;
                Err(io::ErrorKind::TimedOut.into())
            };
            let outcome = pending(s, None, redial, sign_in).await.unwrap();
            assert_eq!(matches!(outcome, Outcome::Retry), restarted);
        }
    }

    fn redirect_options(home: &Path, flags: &[&str]) -> Options {
        let args = ["old.invalid", "5000", "--web", "--no-browser"];
        let mut opts = parse(args.iter().chain(flags).map(OsString::from)).unwrap().unwrap();
        opts.home = home.to_owned();
        opts
    }

    fn failed_request(s: &mut Session, opts: &Options) -> Option<ConnectionRequest> {
        let console = Console {
            input: None,
            art: None,
            used: 0,
            delays: [0; 3],
            later: &[],
        };
        let (request, declined) = console
            .failed(s, opts, false, false, &io::Error::other("refused"))
            .unwrap();
        assert!(!declined);
        assert!(s.lua.globals().get::<bool>("checked").unwrap());
        request
    }

    #[tokio::test]
    async fn failed_ssh_password_dial_refuses_redirects_and_interactive_redial() {
        let home = tempfile::tempdir().unwrap();
        let opts = redirect_options(home.path(), &["--ssh", "guest", "--ssh-password"]);
        let relay = script_io::peers::Relay::new(false);
        let mut game = prepare(&opts, &relay, None).unwrap();
        let s = &mut game.session;
        s.lua
            .load(
                r#"
                registerAnonymousEventHandler("sysDisconnectionEvent", function()
                    local fixed = "SSH endpoints are fixed for this session"
                    local ok, err = connectToServer("other.invalid", 5001)
                    assert(ok == nil and err == fixed)
                    ok, err = connectFromGameLink("telnets://other.invalid:5001")
                    assert(ok == nil and err == fixed)
                    ok, err = reconnect()
                    assert(ok == nil and err == "reconnecting requires non-interactive login")
                    checked = true
                end)
                "#,
            )
            .exec()
            .unwrap();
        assert_eq!(failed_request(s, &opts), None);
        assert!(!destinations::control(s).borrow().switching());
        assert!(destinations::snapshot(s).is_none());
    }

    #[tokio::test]
    async fn failed_tls_dial_preserves_tls_and_retains_history_only_for_same_endpoint() {
        for (host, port, changed) in [
            ("old.invalid", 5000_u16, false),
            ("other.invalid", 5000, true),
            ("old.invalid", 5001, true),
        ] {
            let home = tempfile::tempdir().unwrap();
            let mut opts = redirect_options(home.path(), &["--tls", "--tls-ca", "trusted.pem"]);
            let history = home.path().join("history.json");
            opts.history = Some(history.clone());
            let relay = script_io::peers::Relay::new(false);
            let mut game = prepare(&opts, &relay, None).unwrap();
            let s = &mut game.session;
            s.connect_with_transport(&opts.host, opts.port, mud_client::Transport::Tls);
            s.lua
                .load(
                    r#"
                    assert(createCommandLine("map", 1, 2, 100, 24))
                    assert(setSaveCommandHistory("map", true))
                    "#,
                )
                .exec()
                .unwrap();
            let named = |s: &Session| {
                let mut available = 64 * 1024;
                preferences::named::snapshot(s, "map", &mut available)
            };
            preferences::record(s, "north");
            preferences::named::record(s, "map", "east");
            preferences::flush(s);
            assert_eq!(preferences::snapshot(s).unwrap(), ["north"]);
            assert_eq!(named(s).unwrap(), ["east"]);
            let key = crate::assets::digest(b"map");
            let line = home.path().join(format!("history.json.line-{key}"));
            let main_before = fs::read(&history).unwrap();
            let line_before = fs::read(&line).unwrap();
            s.disconnect();

            s.lua.globals().set("newHost", host).unwrap();
            s.lua.globals().set("newPort", port).unwrap();
            s.lua
                .load(
                    r#"
                    registerAnonymousEventHandler("sysDisconnectionEvent", function()
                        local ok, err = connectFromGameLink("telnet://other.invalid:5001")
                        assert(ok == nil and err == "cannot downgrade a TLS session")
                        assert(connectToServer(newHost, newPort))
                        local h, p, connected = getConnectionInfo()
                        assert(h == "old.invalid" and p == 5000 and not connected)
                        checked = true
                    end)
                    "#,
                )
                .exec()
                .unwrap();
            assert_eq!(failed_request(s, &opts), Some(ConnectionRequest::Reconnect));
            let control = destinations::control(s);
            assert!(control.borrow().switching());
            control.borrow_mut().apply(s, &mut opts);
            assert_eq!((opts.host.as_str(), opts.port), (host, port));
            assert!(opts.tls);
            assert_eq!(
                opts.tls_ca(),
                (host == "old.invalid").then_some(Path::new("trusted.pem"))
            );
            let redirect = opts.host.clone();
            opts.host = "OLD.INVALID".to_owned();
            assert_eq!(opts.tls_ca(), Some(Path::new("trusted.pem")));
            opts.host = redirect;

            // Even attached history is hidden while disconnected.
            s.connect_with_transport(&opts.host, opts.port, mud_client::Transport::Tls);
            if changed {
                assert!(opts.history.is_none());
                assert!(preferences::snapshot(s).is_none());
                assert!(named(s).is_none());
                preferences::record(s, "south");
                preferences::named::record(s, "map", "west");
                preferences::flush(s);
                assert_eq!(fs::read(&history).unwrap(), main_before);
                assert_eq!(fs::read(&line).unwrap(), line_before);
            } else {
                assert_eq!(opts.history.as_ref(), Some(&history));
                assert_eq!(preferences::snapshot(s).unwrap(), ["north"]);
                assert_eq!(named(s).unwrap(), ["east"]);
            }
        }
    }

    #[tokio::test]
    async fn failed_dial_refuses_game_links_without_a_live_confirmation_dialog() {
        let home = tempfile::tempdir().unwrap();
        let opts = redirect_options(home.path(), &[]);
        let relay = script_io::peers::Relay::new(false);
        let mut game = prepare(&opts, &relay, None).unwrap();
        let s = &mut game.session;
        s.lua
            .load(
                r#"
           registerAnonymousEventHandler("sysDisconnectionEvent",function()
               local ok,why=connectFromGameLink("telnet://other.invalid:5001")
               assert(not ok and why:find("active connection"))
               checked=true
           end)
        "#,
            )
            .exec()
            .unwrap();
        assert_eq!(failed_request(s, &opts), None);
        assert!(destinations::snapshot(s).is_none());
    }

    #[tokio::test]
    async fn confirmed_game_link_starts_a_new_budget_after_short_connections() {
        let home = tempfile::tempdir().unwrap();
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let mut opts = redirect_options(home.path(), &[]);
        let relay = script_io::peers::Relay::new(false);
        let mut game = prepare(&opts, &relay, None).unwrap();
        let s = &mut game.session;
        s.connect_with_transport(&opts.host, opts.port, mud_client::Transport::Telnet);
        s.lua
            .load(format!(
                r#"connectFromGameLink("telnet://{}")"#,
                listener.local_addr().unwrap()
            ))
            .exec()
            .unwrap();
        let (id, _) = destinations::snapshot(s).unwrap();
        destinations::respond(s, id, true);
        s.disconnect();
        let (_tx, rx) = mpsc::channel(1);
        let mut console = Console {
            input: Some(Input::Terminal(rx)),
            art: None,
            used: 3,
            delays: [30; 3],
            later: &[],
        };
        let dial = console.dial(s, &mut opts, &mut game.downloads, &mut game.scripts, Start::Retry);
        let _connection = timeout(Duration::from_secs(3), dial).await.unwrap().unwrap().unwrap();
        assert_eq!(console.used, 0);
        assert_eq!(opts.port, listener.local_addr().unwrap().port());
        let _peer = timeout(Duration::from_secs(2), listener.accept())
            .await
            .unwrap()
            .unwrap();
    }

    #[tokio::test]
    async fn script_switch_to_the_same_endpoint_supersedes_a_confirmation() {
        let home = tempfile::tempdir().unwrap();
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let mut opts = redirect_options(home.path(), &[]);
        let relay = script_io::peers::Relay::new(false);
        let mut game = prepare(&opts, &relay, None).unwrap();
        let s = &mut game.session;
        s.connect_with_transport(&opts.host, opts.port, mud_client::Transport::Telnet);
        let port = listener.local_addr().unwrap().port();
        s.lua
            .load(format!(r#"connectFromGameLink("telnet://127.0.0.1:{port}")"#))
            .exec()
            .unwrap();
        let (id, _) = destinations::snapshot(s).unwrap();
        destinations::respond(s, id, true);
        assert!(destinations::control(s).borrow().switching());
        s.lua
            .load(format!(r#"assert(connectToServer("127.0.0.1",{port}))"#))
            .exec()
            .unwrap();
        s.disconnect();
        opts.web = false; // Exercise the noninteractive error instead of waiting in idle.
        let (_tx, rx) = mpsc::channel(1);
        let mut console = Console {
            input: Some(Input::Terminal(rx)),
            art: None,
            used: 3,
            delays: [30; 3],
            later: &[],
        };
        let dial = console.dial(s, &mut opts, &mut game.downloads, &mut game.scripts, Start::Retry);
        let err = timeout(Duration::from_secs(12), dial).await.unwrap().err().unwrap();
        assert_eq!(err.to_string(), "retry limit exhausted");
        assert_eq!(console.used, 3);
        assert!(timeout(Duration::from_millis(100), listener.accept()).await.is_err());
    }

    #[tokio::test]
    async fn confirmed_game_link_retries_a_refused_first_dial_without_the_flag() {
        let home = tempfile::tempdir().unwrap();
        let reserved = tokio::net::TcpSocket::new_v4().unwrap();
        reserved.bind("127.0.0.1:0".parse().unwrap()).unwrap();
        let addr = reserved.local_addr().unwrap();
        let mut opts = redirect_options(home.path(), &[]);
        assert!(!opts.reconnect);
        let relay = script_io::peers::Relay::new(false);
        let mut game = prepare(&opts, &relay, None).unwrap();
        let s = &mut game.session;
        s.connect_with_transport(&opts.host, opts.port, mud_client::Transport::Telnet);
        s.lua
            .load(format!(r#"connectFromGameLink("telnet://{addr}")"#))
            .exec()
            .unwrap();
        let (id, _) = destinations::snapshot(s).unwrap();
        destinations::respond(s, id, true);
        s.disconnect();
        let (tx, rx) = tokio::sync::oneshot::channel();
        let mut ready = Some((tx, reserved));
        let listen = s
            .lua
            .create_function_mut(move |_, ()| {
                let (tx, socket) = ready.take().unwrap();
                tx.send(socket.listen(1).unwrap()).unwrap();
                Ok(())
            })
            .unwrap();
        s.lua.globals().set("listenNow", listen).unwrap();
        s.lua
            .load(r#"registerAnonymousEventHandler("sysDisconnectionEvent",function() listenNow() end)"#)
            .exec()
            .unwrap();
        let (_lines, input) = mpsc::channel(1);
        let mut console = Console {
            input: Some(Input::Terminal(input)),
            art: None,
            used: 3,
            delays: [0; 3],
            later: &[],
        };
        let dial = console.dial(s, &mut opts, &mut game.downloads, &mut game.scripts, Start::Retry);
        let _connection = timeout(Duration::from_secs(12), dial).await.unwrap().unwrap().unwrap();
        assert_eq!(console.used, 1);
        let listener = rx.await.unwrap();
        let _peer = timeout(Duration::from_secs(2), listener.accept())
            .await
            .unwrap()
            .unwrap();
    }

    #[tokio::test]
    async fn cancelled_link_does_not_grant_later_scripts_automatic_retries() {
        let home = tempfile::tempdir().unwrap();
        let reserved = tokio::net::TcpSocket::new_v4().unwrap();
        reserved.bind("127.0.0.1:0".parse().unwrap()).unwrap();
        let addr = reserved.local_addr().unwrap();
        let mut opts = redirect_options(home.path(), &[]);
        assert!(!opts.reconnect);
        let relay = script_io::peers::Relay::new(false);
        let mut game = prepare(&opts, &relay, None).unwrap();
        let s = &mut game.session;
        s.connect_with_transport(&opts.host, opts.port, mud_client::Transport::Telnet);
        s.lua
            .load(format!(r#"connectFromGameLink("telnet://{addr}")"#))
            .exec()
            .unwrap();
        let (id, _) = destinations::snapshot(s).unwrap();
        destinations::respond(s, id, true);
        s.disconnect();
        s.lua
            .load(
                r#"
            failures=0
            registerAnonymousEventHandler("sysDisconnectionEvent",function()
                failures=failures+1
                if failures==1 then
                    tempTimer(0.03,function()
                        disconnect()
                        tempTimer(0.05,function() reconnect() end)
                    end)
                elseif failures==2 then
                    tempTimer(0.2,function() closeProfile() end)
                end
            end)
        "#,
            )
            .exec()
            .unwrap();
        let (_lines, input) = mpsc::channel(1);
        let mut console = Console {
            input: Some(Input::Terminal(input)),
            art: None,
            used: 3,
            delays: [30, 0, 0],
            later: &[],
        };
        let dial = console.dial(s, &mut opts, &mut game.downloads, &mut game.scripts, Start::Retry);
        assert!(timeout(Duration::from_secs(15), dial).await.unwrap().unwrap().is_none());
        assert_eq!(console.used, 2);
        s.lua.load("assert(failures==2)").exec().unwrap();
    }
}
