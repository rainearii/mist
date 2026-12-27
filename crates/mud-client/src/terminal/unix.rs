//! Unix raw mode and Tokio readiness.
use rustix::termios::{
    tcflush, tcgetattr, tcgetwinsize, tcsetattr, InputModes, LocalModes, OptionalActions, QueueSelector,
    SpecialCodeIndex, Termios,
};
use std::collections::VecDeque;
use std::io;
use tokio::io::unix::AsyncFd;
use tokio::signal::unix::{signal, Signal, SignalKind};
use zeroize::Zeroize;

pub fn size() -> io::Result<(u16, u16)> {
    let size = tcgetwinsize(io::stdout())?;
    Ok((size.ws_col, size.ws_row))
}

pub struct Device {
    input: AsyncFd<std::os::fd::OwnedFd>,
    saved: Termios,
    interrupt: Signal,
    terminate: Signal,
    hangup: Signal,
    quit: Signal,
}

impl Device {
    pub fn open() -> io::Result<Self> {
        use std::os::fd::AsFd;
        let stdin = io::stdin().as_fd().try_clone_to_owned()?;
        // SAFETY: The owned duplicate stays open and its descriptor cannot
        // change until the registration is dropped.
        let input = unsafe { AsyncFd::register(stdin) }.map_err(io::Error::from)?;
        let saved = tcgetattr(input.get_ref())?;
        let mut mode = saved.clone();
        mode.local_modes
            .remove(LocalModes::ICANON | LocalModes::ISIG | LocalModes::ECHO | LocalModes::ECHONL | LocalModes::IEXTEN);
        mode.input_modes.remove(InputModes::IXON);
        // Reads must never block Tokio, even after a flush invalidates its readiness.
        mode.special_codes[SpecialCodeIndex::VMIN] = 0;
        mode.special_codes[SpecialCodeIndex::VTIME] = 0;
        let editor = Self {
            input,
            saved,
            interrupt: signal(SignalKind::interrupt())?,
            terminate: signal(SignalKind::terminate())?,
            hangup: signal(SignalKind::hangup())?,
            quit: signal(SignalKind::quit())?,
        };
        tcsetattr(editor.input.get_ref(), OptionalActions::Flush, &mode)?;
        Ok(editor)
    }

    pub fn flush(&mut self) -> io::Result<()> {
        tcflush(self.input.get_ref(), QueueSelector::IFlush)?;
        Ok(())
    }

    pub async fn read(&mut self, pending: &mut VecDeque<u8>) -> io::Result<bool> {
        loop {
            let mut ready = tokio::select! {
                _=self.interrupt.recv()=>return Ok(false),
                _=self.terminate.recv()=>return Ok(false),
                _=self.hangup.recv()=>return Ok(false),
                _=self.quit.recv()=>return Ok(false),
                readable=self.input.readable()=>readable?,
            };
            let mut bytes = [0; 512];
            let n = rustix::io::read(self.input.get_ref(), &mut bytes[..])?;
            if n == 0 {
                if ready.ready().is_read_closed() {
                    return Ok(false);
                }
                ready.clear_ready();
                continue;
            }
            pending.extend(&bytes[..n]);
            bytes.zeroize();
            return Ok(true);
        }
    }
}
impl Drop for Device {
    fn drop(&mut self) {
        let _ = tcsetattr(self.input.get_ref(), OptionalActions::Flush, &self.saved);
    }
}
