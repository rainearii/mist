//! Game connections in a web page. The page reaches the game through a gateway,
//! which also makes any encrypted connection to the game.
use std::error::Error;
use std::io;
use std::path::Path;
use std::time::Duration;

use mud_client::Transport;
use tokio::io::{AsyncRead, AsyncWrite};
use tokio::time::timeout;

use super::{Options, Result};
use crate::web::Socket;

pub trait Stream: AsyncRead + AsyncWrite + Unpin {}
impl<T: AsyncRead + AsyncWrite + Unpin> Stream for T {}

pub(crate) type Connection = (Box<dyn Stream>, Transport);

#[derive(Default)]
pub(crate) struct DesktopSsh {
    pub connected: Option<Connection>,
    pub early: Option<io::Result<Result<Connection>>>,
    /// Always None: the page never learns the game's address.
    pub peer: std::cell::Cell<Option<std::net::IpAddr>>,
}

pub(crate) async fn prepare(_: &mut Options) -> Result<()> {
    Ok(())
}

#[derive(Clone, Copy)]
pub(crate) struct Prompts;

impl Prompts {
    pub(crate) fn for_session(_: bool, _: bool) -> Self {
        Self
    }
}

pub async fn dial(options: &Options) -> io::Result<Socket> {
    if options.proxy.is_some() {
        return Err(io::Error::other("Proxies are not available in the browser version"));
    }
    timeout(Duration::from_secs(20), crate::web::open(&options.host, options.port)).await?
}

pub async fn negotiate(socket: Socket, options: &Options, _: Prompts) -> Result<Connection> {
    if options.ssh.is_some() || options.tls {
        return Err("This connection type is not available in the browser version yet".into());
    }
    Ok((Box::new(socket), options.expected_transport()))
}

impl Options {
    pub(crate) fn tls_ca(&self) -> Option<&Path> {
        None
    }
}

pub(crate) fn transient_tls(_: &(dyn Error + 'static)) -> bool {
    false
}
