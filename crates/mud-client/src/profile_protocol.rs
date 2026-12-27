//! Shared by the desktop parent and the Lua host. Each child has its own
//! anonymous pipe pair. The launcher supplies the sender name, never Lua.
use serde::{Deserialize, Serialize};
use std::io::{self, BufRead, Read};

pub const LIMIT: usize = 64 * 1024;

#[derive(Serialize, Deserialize, Debug, PartialEq)]
pub enum Scalar {
    Bytes(Vec<u8>),
    Number(f64),
    Boolean(bool),
    Nil,
}

#[derive(Serialize, Deserialize, Debug, PartialEq, Clone)]
pub struct SshPrompt {
    pub id: String,
    pub address: String,
    // A host fingerprint to verify, or None to unlock the chosen key.
    pub fingerprint: Option<String>,
    // Set when the fingerprint is that of a TLS certificate.
    #[serde(default)]
    pub certificate: Option<Certificate>,
    // A failure to show. There is nothing to decide.
    #[serde(default)]
    pub problem: Option<String>,
}

/// Why a certificate needs a decision. Written by the client, not the server.
#[derive(Serialize, Deserialize, Debug, PartialEq, Clone)]
pub struct Certificate {
    pub reasons: Vec<String>,
    pub dates: Option<(String, String)>,
}

#[derive(Serialize, Deserialize)]
pub struct SshAnswer {
    pub id: String,
    pub answer: Option<String>,
}

#[derive(Serialize, Deserialize, Debug, PartialEq)]
pub enum Request {
    Ssh(SshPrompt),
    SshFinished,
    Broadcast(String, Vec<Scalar>),
    Focus(String),
    Open(String),
}

#[derive(Serialize, Deserialize, Debug, PartialEq)]
pub enum Incoming {
    Event(String, String, Vec<Scalar>),
    Profiles(Vec<String>),
    Focus,
}

// Preserve alignment even if an ordinary Lua print writes an oversized line.
pub fn frames(mut reader: impl BufRead, mut receive: impl FnMut(&[u8]) -> bool) -> io::Result<()> {
    let mut bytes = Vec::new();
    loop {
        bytes.fill(0);
        bytes.clear();
        if reader.by_ref().take((LIMIT + 1) as u64).read_until(b'\n', &mut bytes)? == 0 {
            return Ok(());
        }
        if bytes.last() != Some(&b'\n') {
            reader.skip_until(b'\n')?;
            continue;
        }
        if bytes.len() <= LIMIT && !receive(&bytes[..bytes.len() - 1]) {
            return Ok(());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn resync_after_non_protocol_output() {
        let mut bytes = vec![1; LIMIT * 3];
        bytes.extend_from_slice(b"\nvalid\n");
        let mut count = 0;
        frames(bytes.as_slice(), |line| {
            assert_eq!(line, b"valid");
            count += 1;
            true
        })
        .unwrap();
        assert_eq!(count, 1);
    }
}
