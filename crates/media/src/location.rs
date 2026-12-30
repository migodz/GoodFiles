//! What the separate process asks about a path before it opens the file.

use crate::extract::only_in_cloud;
use crate::source::wait;
use gf_contracts::{ErrorCode, ErrorInfo};
use std::fs::Metadata;
use std::path::Path;
use std::sync::mpsc::sync_channel;

/// Fails with `offline` when the location does not answer, and with `onlyInCloud` for a file
/// that would be downloaded. Asks on a thread of its own, because nothing can interrupt it;
/// meanwhile the process says that it is alive.
pub fn look(path: &Path, alive: &dyn Fn()) -> Result<Metadata, ErrorInfo> {
    let path = path.to_owned();
    let (send, answer) = sync_channel(1);
    let thread = std::thread::Builder::new().name("look".into());
    let started = thread.spawn(move || {
        // Nobody listens any more when the answer comes too late.
        let _ = send.send(std::fs::metadata(path));
    });
    started.map_err(|error| ErrorInfo::from_io(&error))?;
    let metadata = wait(&answer, alive).and_then(|metadata| metadata);
    let metadata = metadata.map_err(|error| ErrorInfo::from_io(&error))?;
    match only_in_cloud(&metadata) {
        true => Err(ErrorCode::OnlyInCloud.into()),
        false => Ok(metadata),
    }
}
