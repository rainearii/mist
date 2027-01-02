//! A web page cannot reach the Discord program.
use super::{watch, Activity};

pub(super) async fn run(_: watch::Sender<Activity>) {}
