//! A web page cannot accept connections from an assistant.
use crate::Session;
use serde_json::{json, Value};

const REFUSED: &str = "MCP is not available in the browser version";

pub enum Job {}

#[derive(Clone, Copy, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Preferences {
    pub enabled: bool,
    #[serde(default)]
    pub lua: bool,
    pub port: u16,
    pub remember: bool,
    #[serde(default)]
    pub peer: Option<std::net::Ipv4Addr>,
}

pub struct Server;

impl Server {
    pub async fn start(_: &Session) -> Self {
        Self
    }
    pub fn status(&self) -> Value {
        json!({"supported": false, "source": "off", "lua": false, "port": null, "remember": false, "error": null})
    }
    pub async fn configure(&mut self, _: Preferences) -> Result<Value, &'static str> {
        Err(REFUSED)
    }
    pub async fn recv(&mut self) -> Option<Job> {
        std::future::pending().await
    }
    pub fn capture(&mut self, _: &Session) {}
    pub fn handle(&self, _: &mut Session, job: Job) {
        match job {}
    }
}

pub async fn bridge(_: Option<&str>, _: Option<u16>) -> crate::Result<()> {
    Err(REFUSED.into())
}

pub mod tailnet {
    use std::ffi::OsString;

    pub async fn devices() -> serde_json::Value {
        serde_json::Value::Null
    }
    pub fn pair(_: &[OsString]) -> crate::Result<()> {
        Err(super::REFUSED.into())
    }
    pub fn launch(_: &[OsString]) -> crate::Result<()> {
        Err(super::REFUSED.into())
    }
}
