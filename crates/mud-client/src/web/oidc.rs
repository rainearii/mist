use crate::{transport, Result};
use std::path::Path;

/// Never made: `load` refuses every file.
pub(crate) enum Config {}

const UNAVAILABLE: &str = "Browser sign-in is not available in the browser version yet";

impl Config {
    pub fn load(_: &Path, _: &str, _: u16) -> std::result::Result<Self, &'static str> {
        Err(UNAVAILABLE)
    }
}

pub(crate) async fn connect(_: &crate::Options) -> Result<transport::Connection> {
    Err(UNAVAILABLE.into())
}
