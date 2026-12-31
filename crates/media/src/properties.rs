//! `media.properties`: what files say about themselves, for many files at once.
//!
//! Which reader knows a file is decided by its kind. A module adds its own with
//! [`Readers::add`] in `register_isolated`.

use crate::Media;
use crate::extract::of_file;
use crate::location::look;
use gf_contracts::media::{
    GetProperties, Properties, PropertiesOfItems, PropertiesParams, Property, PropertyKey,
};
use gf_contracts::{ErrorCode, ErrorInfo, FileKind};
use gf_runtime::{Builder, CancelToken, Context, Result};
use gf_worker::{Call, Failure, FilePath, Profile, Services, Workers};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

const MOST_ITEMS: usize = 200;
/// Files for which one call is made. Cancelling and a crash concern all of them.
const TOGETHER: usize = 20;
const AT_ONCE: usize = 2;

/// Reads the properties of one file in the separate process. It may leave out those that are
/// not among the keys, if there are any, and calls the function between units of work.
pub type Reader = fn(&Path, &[PropertyKey], &dyn Fn()) -> Result<Vec<Property>>;

#[derive(Default)]
pub struct Readers(HashMap<FileKind, Reader>);

impl Readers {
    pub fn add(&mut self, kinds: &[FileKind], reader: Reader) {
        for &kind in kinds {
            let previous = self.0.insert(kind, reader);
            debug_assert!(previous.is_none(), "two readers for {kind:?}");
        }
    }

    pub fn register(self, services: &mut Services) {
        services.add::<ReadProperties>(move |task, params| {
            let alive = || task.alive();
            let read = |file: &FilePath| {
                alive();
                match self.read(&file.0, &params.keys, &alive) {
                    Ok(items) => Properties { items, error: None },
                    Err(error) => failed(error),
                }
            };
            Ok(params.files.iter().map(read).collect::<Vec<_>>().into())
        });
    }

    fn read(&self, path: &Path, keys: &[PropertyKey], alive: &dyn Fn()) -> Result<Vec<Property>> {
        let extension = path.extension().and_then(|extension| extension.to_str());
        let kind = FileKind::of_extension(extension.unwrap_or(""));
        if look(path, alive)?.is_dir() {
            return Ok(vec![]);
        }
        let Some(reader) = self.0.get(&kind) else {
            return Ok(vec![]);
        };
        // A panic is the fault of this file and not of the others.
        let read = std::panic::AssertUnwindSafe(|| reader(path, keys, alive));
        let read = std::panic::catch_unwind(read);
        let mut found = read.unwrap_or_else(|_| Err(ErrorCode::Corrupt.into()))?;
        found.retain(|property| keys.is_empty() || keys.contains(&property.key));
        Ok(found)
    }
}

fn failed(error: ErrorInfo) -> Properties {
    Properties {
        items: vec![],
        error: Some(error),
    }
}

#[derive(Serialize, Deserialize)]
struct FilesAndKeys {
    files: Vec<FilePath>,
    keys: Vec<PropertyKey>,
}

enum ReadProperties {}

impl Call for ReadProperties {
    const NAME: &'static str = "media.readProperties";
    /// A library may say nothing while it reads a large file.
    const LIMIT: Option<Duration> = Some(Duration::from_secs(20));
    type Params = FilesAndKeys;
    /// As many as files, in their order.
    type Result = Vec<Properties>;
}

pub struct PropertiesOfFiles(Workers);

impl Default for PropertiesOfFiles {
    fn default() -> Self {
        Self::new(None)
    }
}

pub fn register(media: &Arc<Media>, builder: &mut Builder) {
    let this = media.clone();
    builder.command::<GetProperties>(move |context, params| {
        let read = |cancel: &CancelToken| this.properties.read(context, &params, cancel);
        this.requests.run(context, params.request, read)
    });
}

impl PropertiesOfFiles {
    pub fn new(program: Option<PathBuf>) -> Self {
        let workers = Workers::new(Profile::Files, AT_ONCE);
        Self(match program {
            Some(program) => workers.program(program),
            None => workers,
        })
    }

    fn read(
        &self,
        context: &Context,
        params: &PropertiesParams,
        cancel: &CancelToken,
    ) -> Result<PropertiesOfItems> {
        if params.items.len() > MOST_ITEMS {
            return Err(ErrorCode::InvalidRequest.into());
        }
        let paths = params.items.iter().map(|item| context.path_of(item));
        let (mut known, mut unknown) = (Vec::new(), Vec::new());
        for (place, path) in paths.enumerate() {
            match path {
                Ok(path) => known.push((place, path)),
                Err(error) => unknown.push((place, failed(error))),
            }
        }
        let mut found = unknown;
        for part in known.chunks(TOGETHER) {
            let files: Vec<&Path> = part.iter().map(|(_, path)| path.as_path()).collect();
            let read = self.read_together(&files, &params.keys, cancel)?;
            for ((place, path), mut properties) in part.iter().zip(read) {
                let error = properties.error.take();
                properties.error = error.map(|error| error.at(path.to_string_lossy()));
                found.push((*place, properties));
            }
        }
        found.sort_by_key(|(place, _)| *place);
        Ok(PropertiesOfItems {
            items: found
                .into_iter()
                .map(|(_, properties)| properties)
                .collect(),
        })
    }

    /// When the process ends because of one of the files, each is read on its own.
    fn read_together(
        &self,
        files: &[&Path],
        keys: &[PropertyKey],
        cancel: &CancelToken,
    ) -> Result<Vec<Properties>> {
        let params = FilesAndKeys {
            files: files.iter().map(|&path| FilePath::from(path)).collect(),
            keys: keys.to_vec(),
        };
        let failure = match self.0.call::<ReadProperties>(&params, cancel) {
            Ok(answer) if answer.result.len() == files.len() => return Ok(answer.result),
            Ok(_) => Failure::Crashed,
            Err(failure @ (Failure::Cancelled | Failure::NotStarted(_))) => {
                return Err(failure.into());
            }
            Err(failure) => failure,
        };
        if files.len() == 1 {
            return Ok(vec![failed(of_file(failure))]);
        }
        let mut found = Vec::new();
        for file in files.chunks(1) {
            found.extend(self.read_together(file, keys, cancel)?);
        }
        Ok(found)
    }
}
