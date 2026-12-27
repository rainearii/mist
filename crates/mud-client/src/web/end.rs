//! The browser build is one thread, starts no programs and has no process to end.
use crate::bridge::Command;
use mud_lua::interrupt::Interrupt;
use tokio::sync::mpsc::Sender;

pub(crate) fn follow_quit(_: Interrupt, _: Option<Sender<Command>>) {}

pub(crate) fn soon(_: Interrupt, _: u64) {}
