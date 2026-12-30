//! The model that runs on this computer: its download, the program that runs it, and how it is
//! asked.

pub mod catalog;
mod chat;
pub mod install;
mod program;
pub mod server;
mod system;

pub use chat::LocalChat;
pub use install::Installer;
pub use server::{Endpoint, Lease, Server};

use catalog::ProgramFile;
use gf_contracts::ErrorInfo;
use gf_runtime::{CancelToken, Result};
use std::io::Read;
use std::path::{Path, PathBuf};
use system::Sha256;

/// Everything that is needed to run the model.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModelFiles {
    pub model: PathBuf,
    /// Lets the model see pictures.
    pub vision: PathBuf,
    /// Folder of the program, and what has to be in it.
    pub program: PathBuf,
    pub contents: &'static [ProgramFile],
}

/// SHA-256 of all that comes from `from`, in lower case.
fn digest(mut from: impl Read, cancel: &CancelToken) -> Result<String> {
    let failed = |error| ErrorInfo::from_io(&error);
    let mut hash = Sha256::new().map_err(failed)?;
    let mut buffer = vec![0; 1 << 20];
    loop {
        cancel.check()?;
        match from.read(&mut buffer).map_err(failed)? {
            0 => break,
            read => hash.add(&buffer[..read]).map_err(failed)?,
        }
    }
    Ok(hex(&hash.finish().map_err(failed)?))
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// Zero for a file that is not there.
fn length(path: &Path) -> u64 {
    std::fs::metadata(path).map_or(0, |data| if data.is_file() { data.len() } else { 0 })
}
