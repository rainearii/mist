//! A web page has no terminal.
use crate::Session;
use std::time::Duration;

pub enum Terminal {}

impl Terminal {
    pub fn new(_: bool) -> Option<Self> {
        None
    }
    pub fn refresh(&mut self, _: &mut Session) {
        match *self {}
    }
    pub fn next_check(&self) -> Duration {
        match *self {}
    }
}

pub mod editor {
    use crate::{bridge::Command, Session};
    use std::io;

    pub enum Editor {}

    impl Editor {
        pub fn available() -> bool {
            false
        }
        pub fn open() -> io::Result<Self> {
            Err(io::ErrorKind::Unsupported.into())
        }
        pub fn disconnect(&mut self) -> io::Result<()> {
            match *self {}
        }
        pub fn sync(&mut self, _: &Session) -> io::Result<()> {
            match *self {}
        }
        pub fn display(&self, _: &str) -> io::Result<()> {
            match *self {}
        }
        pub async fn recv(&mut self) -> io::Result<Option<Command>> {
            match *self {}
        }
    }
}
