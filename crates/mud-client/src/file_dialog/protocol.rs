//! Private process protocol shared with the Linux desktop helper.
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

#[derive(Serialize, Deserialize, Debug)]
#[serde(deny_unknown_fields)]
pub struct Request {
    pub parent: u32,
    pub file: bool,
    pub title: String,
    pub directory: Option<PathBuf>,
}

impl Request {
    pub fn valid(&self) -> bool {
        self.title.len() <= 512
            && !self.title.chars().any(char::is_control)
            && self.directory.as_ref().is_none_or(|p| {
                p.is_absolute() && p.as_os_str().len() <= 4096 && !p.as_os_str().as_encoded_bytes().contains(&0)
            })
    }
}
