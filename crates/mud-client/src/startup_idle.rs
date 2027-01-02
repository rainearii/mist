//! Run timers and local input during startup cancellation or retry backoff.
use super::*;
use mud_lua::automation::wire::ConnectionRequest;

pub(super) async fn open(
    web: bool,
    no_browser: bool,
    home: PathBuf,
    art: art::Art,
    cancelled: bool,
    interrupt: mud_lua::interrupt::Interrupt,
) -> io::Result<Option<Input>> {
    if web {
        return Ok(Some(Input::Web(bridge::start(art, no_browser, home, interrupt).await?)));
    }
    #[cfg(any(unix, windows))]
    if terminal::editor::Editor::available() {
        return Ok(Some(Input::Interactive(Box::new(terminal::editor::Editor::open()?))));
    }
    Ok((!cancelled).then(piped_input))
}

pub(super) fn cancel_pending(session: &Session) {
    destinations::control(session).borrow_mut().cancel_switch();
    session.profile.automation.borrow_mut().wire.request = None;
}

#[derive(Debug, PartialEq, Eq)]
pub(super) enum Wake {
    Close,
    Stop,
    Manual,
    Script,
    Due,
}

/// Who may open the connection again without restarting the profile.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Redial {
    /// A typed SSH password was used once and is not kept.
    No,
    /// Signing in opens the browser, which scripts must not do.
    Player,
    Any,
}

impl Redial {
    pub fn of(options: &Options) -> Self {
        match options {
            Options { password: true, .. } => Self::No,
            _ if options.signs_in_with_browser() => Self::Player,
            _ => Self::Any,
        }
    }
}

pub(super) async fn wait(
    session: &mut Session,
    input: &mut Input,
    downloads: &mut downloads::Downloads,
    scripts: &mut script_io::ScriptIo,
    redial: Redial,
    deadline: Option<Instant>,
) -> Result<Wake> {
    let controls = destinations::control(session);
    let can_dial = redial != Redial::No;
    let mut links = links::Links::default();
    let walk = walking::Walk::default();
    let mut next_frame = Instant::now();
    #[cfg(any(unix, windows))]
    let mut terminal = terminal::Terminal::new(matches!(input, Input::Interactive(_)));
    let wake = loop {
        #[cfg(any(unix, windows))]
        if let Some(tty) = &mut terminal {
            tty.refresh(session);
        }
        #[cfg(any(unix, windows))]
        if let Input::Interactive(tty) = input {
            tty.sync(session)?;
        }
        if session.take_stop() {
            next_frame = Instant::now();
        }
        session.tick();
        session.take_output();
        attempts::show_refusal(session);
        display(session, input)?;
        if controls.borrow().closing() || input.is_closed() {
            return Ok(Wake::Close);
        }
        let request = session.profile.automation.borrow_mut().wire.request.take();
        if request == Some(ConnectionRequest::Disconnect) {
            controls.borrow_mut().cancel_switch();
            if deadline.is_some() {
                return Ok(Wake::Stop);
            }
        } else if request == Some(ConnectionRequest::Reconnect) || controls.borrow().switching() {
            if redial != Redial::Any {
                controls.borrow_mut().cancel_switch();
                let message = if can_dial {
                    "A script asked to reconnect. Type /reconnect to sign in again.\n"
                } else {
                    "Restart the profile to authenticate again.\n"
                };
                attempts::notice(session, message);
            } else if deadline.is_none() {
                break Wake::Script;
            }
        }
        let mut delay = session
            .profile
            .automation
            .borrow()
            .next_timer_in()
            .unwrap_or(Duration::from_secs(60));
        if let Some(at) = deadline {
            let remaining = at.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                break Wake::Due;
            }
            delay = delay.min(remaining);
        }
        if let Some(remaining) = session.map_autosave_wait() {
            delay = delay.min(remaining);
        }
        if let Some(remaining) = session.server_wrap_wait() {
            delay = delay.min(remaining);
        }
        #[cfg(any(unix, windows))]
        if let Some(tty) = &terminal {
            delay = delay.min(tty.next_check());
        }
        if let Input::Web(ui) = &*input {
            if Instant::now() >= next_frame {
                screen::publish_with_startup(ui, &mut links, session, &walk, &serde_json::Value::Null, Some(can_dial));
                next_frame = Instant::now() + Duration::from_millis(100);
            }
            delay = delay.min(next_frame.saturating_duration_since(Instant::now()));
        }
        tokio::select! {
            _ = sleep(delay) => {},
            Some(c) = downloads.recv() => c.deliver(session)?,
            Some(c) = scripts.recv() => scripts.deliver(session,c)?,
            command = input.recv() => match command? {
                Some(Command::Focus{focused}) => attention::focus(session,focused),
                Some(Command::MousePosition{x,y}) => screen::mouse_position(session,x,y),
                Some(Command::Resize{cols,rows,width,height,device}) => screen::resize(session,cols,rows,width,height,device)?,
                Some(Command::Scrollback{request,reply}) => {
                    if let Input::Web(ui) = &*input { request.answer(ui,session,reply); }
                }
                Some(Command::Notepad{request,reply}) => {
                    if !reply.is_closed() { let _ = reply.send(request.run(session)); }
                }
                Some(Command::Page{revision,to}) => screen::page(session,revision,to),
                Some(Command::Latest{revision,name}) => screen::latest(session,revision,name.as_deref()),
                Some(Command::StartupReconnect) if can_dial && !session.remote_echo => break Wake::Manual,
                Some(Command::StopRetry) if deadline.is_some() => {
                    cancel_pending(session);
                    return Ok(Wake::Stop);
                }
                Some(Command::Send{text,secret:false,..}) if can_dial && text == "/reconnect" => break Wake::Manual,
                Some(Command::PauseAutomation{generation,paused}) => {
                    if pause_automation(session,input,generation,paused) { next_frame = Instant::now(); }
                }
                Some(Command::SwitchOn{call}) => {
                    if switch_on(session,call) { next_frame = Instant::now(); }
                }
                None | Some(Command::Quit) => return Ok(Wake::Close),
                _ => {}
            }
        }
    };
    // Discard partial lines, local recall and queued keystrokes across the dial.
    #[cfg(any(unix, windows))]
    if let Input::Interactive(tty) = input {
        tty.disconnect()?;
    }
    attempts::show_dialing(session, &wake);
    // Retire the idle prompt before the dial, including a script-initiated one.
    if let Input::Web(ui) = &*input {
        screen::publish(ui, &mut links, session, &walk, &serde_json::Value::Null);
    }
    Ok(wake)
}
