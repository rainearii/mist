//! Decode the snapshot envelope without applying settings or running scripts.
#[path = "snapshot_review.rs"]
pub(crate) mod review;

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Snapshot {
    pub(crate) version: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) console: Option<review::ConsoleSettings>,
    pub(crate) config: BTreeMap<String, serde_json::Value>,
    pub(crate) automation: serde_json::Value,
}

pub(crate) fn checked_snapshot(
    bytes: &[u8],
    expected: Option<&std::ffi::OsStr>,
) -> Result<Snapshot, Box<dyn std::error::Error>> {
    if let Some(expected) = expected {
        if Some(review::revision(bytes).as_str()) != expected.to_str() {
            return Err("snapshot changed after review. Review the file again before restoring it".into());
        }
    }
    let snapshot: Snapshot = serde_json::from_slice(bytes)?;
    if snapshot.version != 1 {
        return Err("unsupported profile snapshot version".into());
    }
    if let Some(console) = &snapshot.console {
        console.validate()?;
    }
    Ok(snapshot)
}
