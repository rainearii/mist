//! The game connection, carried by the page to a gateway.
use std::cell::RefCell;
use std::collections::{HashMap, VecDeque};
use std::io;
use std::pin::Pin;
use std::task::{ready, Context, Poll, Waker};
use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};

extern "C" {
    fn mist_socket_open(id: u32, host: *const u8, len: usize, port: u32);
    fn mist_encrypted(host: *const u8, len: usize, port: u32) -> bool;
    fn mist_socket_send(id: u32, data: *const u8, len: usize);
    fn mist_socket_close(id: u32);
}

#[derive(Default)]
struct State {
    opened: bool,
    closed: bool,
    /// Why the gateway closed the connection, if it said so.
    reason: String,
    received: VecDeque<u8>,
    waker: Option<Waker>,
}

thread_local! {
    static SOCKETS: RefCell<(u32, HashMap<u32, State>)> = RefCell::default();
}

/// Closes the page's connection when dropped, also while it is still opening.
pub(crate) struct Socket(u32);

impl Socket {
    fn poll<T>(&self, cx: &Context<'_>, ready: impl FnOnce(&mut State) -> Option<T>) -> Poll<T> {
        SOCKETS.with_borrow_mut(|(_, sockets)| {
            let state = sockets.get_mut(&self.0).expect("open until dropped");
            match ready(state) {
                Some(value) => Poll::Ready(value),
                None => {
                    state.waker = Some(cx.waker().clone());
                    Poll::Pending
                }
            }
        })
    }
}

pub(crate) async fn open(host: &str, port: u16) -> io::Result<Socket> {
    let id = SOCKETS.with_borrow_mut(|(last, sockets)| {
        *last += 1;
        sockets.insert(*last, State::default());
        *last
    });
    let socket = Socket(id);
    // SAFETY: the page copies the host before it returns.
    unsafe { mist_socket_open(id, host.as_ptr(), host.len(), port.into()) };
    let opened = std::future::poll_fn(|cx| socket.poll(cx, |s| (s.opened || s.closed).then_some(s.opened))).await;
    if opened {
        Ok(socket)
    } else {
        Err(io::ErrorKind::ConnectionRefused.into())
    }
}

/// True for a game that the site lists with `tls`. The page itself needs HTTPS.
pub(crate) fn encrypted(host: &str, port: u16) -> bool {
    // SAFETY: the page reads the host before it returns.
    unsafe { mist_encrypted(host.as_ptr(), host.len(), port.into()) }
}

/// Events: 0 opened, 1 data, 2 closed, with the reason as data.
///
/// # Safety
/// The buffer must come from `alloc` with this length.
pub(super) unsafe extern "C" fn event(id: u32, kind: u32, data: *mut u8, len: usize) {
    let data = super::take(data, len);
    let waker = SOCKETS.with_borrow_mut(|(_, sockets)| {
        let state = sockets.get_mut(&id)?;
        match kind {
            0 => state.opened = true,
            1 => state.received.extend(data),
            _ => {
                state.closed = true;
                state.reason = String::from_utf8_lossy(&data).into_owned();
            }
        }
        state.waker.take()
    });
    if let Some(waker) = waker {
        waker.wake();
    }
}

impl AsyncRead for Socket {
    fn poll_read(self: Pin<&mut Self>, cx: &mut Context<'_>, buf: &mut ReadBuf<'_>) -> Poll<io::Result<()>> {
        let bytes = ready!(self.poll(cx, |state| {
            let (first, _) = state.received.as_slices();
            let part = first[..first.len().min(buf.remaining())].to_vec();
            state.received.drain(..part.len());
            if part.is_empty() && !state.reason.is_empty() {
                return Some(Err(io::Error::new(
                    io::ErrorKind::ConnectionAborted,
                    std::mem::take(&mut state.reason),
                )));
            }
            (!part.is_empty() || state.closed).then_some(Ok(part))
        }))?;
        buf.put_slice(&bytes);
        Poll::Ready(Ok(()))
    }
}

impl AsyncWrite for Socket {
    // The page queues what it cannot send yet. A player's input stays small.
    fn poll_write(self: Pin<&mut Self>, _: &mut Context<'_>, buf: &[u8]) -> Poll<io::Result<usize>> {
        if SOCKETS.with_borrow(|(_, sockets)| sockets[&self.0].closed) {
            return Poll::Ready(Err(io::ErrorKind::BrokenPipe.into()));
        }
        // SAFETY: the page copies the data before it returns.
        unsafe { mist_socket_send(self.0, buf.as_ptr(), buf.len()) };
        Poll::Ready(Ok(buf.len()))
    }
    fn poll_flush(self: Pin<&mut Self>, _: &mut Context<'_>) -> Poll<io::Result<()>> {
        Poll::Ready(Ok(()))
    }
    fn poll_shutdown(self: Pin<&mut Self>, _: &mut Context<'_>) -> Poll<io::Result<()>> {
        // SAFETY: closing twice is allowed.
        unsafe { mist_socket_close(self.0) };
        Poll::Ready(Ok(()))
    }
}

impl Drop for Socket {
    fn drop(&mut self) {
        SOCKETS.with_borrow_mut(|(_, sockets)| sockets.remove(&self.0));
        // SAFETY: closing twice is allowed.
        unsafe { mist_socket_close(self.0) };
    }
}
