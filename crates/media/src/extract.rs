//! `media.extractText`: text for the content index.

use crate::Media;
use crate::text::ReadText;
use gf_contracts::media::{CancelExtraction, ExtractText, ExtractTextParams, ExtractedText};
use gf_contracts::{Empty, ErrorCode, ErrorInfo};
use gf_runtime::{Builder, CancelToken, Context, Result, WindowId};
use gf_worker::{Failure, FilePath, Profile, Workers};
use std::collections::HashMap;
use std::collections::hash_map::Entry;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};

/// Indexing must leave the processors to what the user does.
const AT_ONCE: usize = 2;

type Key = (WindowId, u32);

pub struct Extractions {
    workers: Workers,
    running: Mutex<HashMap<Key, CancelToken>>,
}

impl Default for Extractions {
    fn default() -> Self {
        Self::new(None)
    }
}

pub fn register(media: &Arc<Media>, builder: &mut Builder) {
    let this = media.clone();
    builder.command::<ExtractText>(move |context, params| this.extractions.run(context, &params));
    let this = media.clone();
    builder.command::<CancelExtraction>(move |context, params| {
        let key = (context.window(), params.extraction);
        if let Some(cancel) = this.extractions.lock().get(&key) {
            cancel.cancel();
        }
        Ok(Empty {})
    });
}

impl Extractions {
    pub fn new(program: Option<PathBuf>) -> Self {
        let workers = Workers::new(Profile::Files, AT_ONCE);
        Self {
            workers: match program {
                Some(program) => workers.program(program),
                None => workers,
            },
            running: Mutex::default(),
        }
    }

    fn lock(&self) -> MutexGuard<'_, HashMap<Key, CancelToken>> {
        self.running.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn run(&self, context: &Context, params: &ExtractTextParams) -> Result<ExtractedText> {
        let path = context.path_of(&params.item)?;
        let key = (context.window(), params.extraction);
        let cancel = CancelToken::new();
        match self.lock().entry(key) {
            Entry::Occupied(_) => return Err(ErrorCode::InvalidRequest.into()),
            Entry::Vacant(place) => place.insert(cancel.clone()),
        };
        let result = self.extract(&path, &cancel);
        self.lock().remove(&key);
        result.map_err(|error| error.at(path.to_string_lossy()))
    }

    fn extract(&self, path: &Path, cancel: &CancelToken) -> Result<ExtractedText> {
        let metadata = std::fs::metadata(path).map_err(|error| ErrorInfo::from_io(&error))?;
        if metadata.is_dir() {
            return Err(ErrorCode::Unsupported.into());
        }
        if only_in_cloud(&metadata) {
            return Err(ErrorCode::OnlyInCloud.into());
        }
        let answer = self
            .workers
            .call::<ReadText>(&FilePath::from(path), cancel)
            .map_err(of_file)?;
        let table = answer.result;
        Ok(ExtractedText {
            paragraphs: table.read(&answer.bytes).ok_or(ErrorCode::Corrupt)?,
            truncated: table.truncated(),
        })
    }
}

/// A file that ends the process, or makes a reader panic, is damaged.
fn of_file(failure: Failure) -> ErrorInfo {
    match failure {
        Failure::Crashed | Failure::NoAnswer => ErrorCode::Corrupt.into(),
        Failure::Refused(error) if error.code == ErrorCode::Internal => ErrorCode::Corrupt.into(),
        failure => failure.into(),
    }
}

/// Reading such a file would download it.
#[cfg(windows)]
fn only_in_cloud(metadata: &std::fs::Metadata) -> bool {
    use std::os::windows::fs::MetadataExt;
    use windows::Win32::Storage::FileSystem::{
        FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS, FILE_ATTRIBUTE_RECALL_ON_OPEN,
    };
    let recalled = FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS.0 | FILE_ATTRIBUTE_RECALL_ON_OPEN.0;
    metadata.file_attributes() & recalled != 0
}

#[cfg(not(windows))]
fn only_in_cloud(_: &std::fs::Metadata) -> bool {
    false
}
