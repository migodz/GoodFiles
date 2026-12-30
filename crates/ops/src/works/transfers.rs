use super::split;
use crate::paths::shown;
use crate::transfer::{Entry, Mode, Opened, Transfer};
use crate::work::{Tools, Work, take_chosen};
use gf_contracts::{ErrorCode, ErrorInfo};
use gf_runtime::Result;
use std::path::{Path, PathBuf};

/// Copies or moves items into a folder.
pub struct Transfers {
    mode: Mode,
    verify: bool,
    entries: Vec<Entry>,
    folders: Vec<Opened>,
}

impl Transfers {
    pub fn copy(items: Vec<PathBuf>, folder: &Path, verify: bool) -> Result<Self> {
        Self::new(Mode::Copy, items, folder, verify)
    }

    pub fn relocate(items: Vec<PathBuf>, folder: &Path, verify: bool) -> Result<Self> {
        Self::new(Mode::Move, items, folder, verify)
    }

    fn new(mode: Mode, items: Vec<PathBuf>, folder: &Path, verify: bool) -> Result<Self> {
        let entry = |source: PathBuf| match source.file_name() {
            Some(name) => Ok(Entry {
                target: folder.join(name),
                source,
                decision: None,
            }),
            // A drive.
            None => Err(ErrorInfo::new(ErrorCode::InvalidRequest).at(shown(&source))),
        };
        let entries = items.into_iter().map(entry).collect::<Result<_>>()?;
        Ok(Self::of(mode, entries, verify))
    }

    pub(super) fn of(mode: Mode, entries: Vec<Entry>, verify: bool) -> Self {
        Self {
            mode,
            verify,
            entries,
            folders: vec![],
        }
    }

    /// See [`Work::split`].
    pub(super) fn take(&mut self, chosen: &[usize]) -> Self {
        Self {
            mode: self.mode,
            verify: self.verify,
            entries: take_chosen(&mut self.entries, chosen),
            folders: self.folders.iter().map(Opened::again).collect(),
        }
    }

    pub(super) fn add(&mut self, entries: Vec<Entry>) {
        self.entries.extend(entries);
    }

    /// Items that failed, in the order of the errors.
    pub(super) fn left(&self) -> &[Entry] {
        &self.entries
    }
}

impl Work for Transfers {
    fn run(&mut self, tools: &Tools<'_>) -> Result<Vec<ErrorInfo>> {
        let entries = std::mem::take(&mut self.entries);
        let folders = std::mem::take(&mut self.folders);
        let mut outcome = Transfer {
            verify: self.verify,
            ..Transfer::new(tools, self.mode)
        }
        .run(entries, folders);
        self.folders = std::mem::take(&mut outcome.folders);
        let (errors, entries) = split(outcome);
        self.entries = entries;
        tools.control.check()?;
        Ok(errors)
    }

    fn split(&mut self, chosen: &[usize]) -> Option<Box<dyn Work>> {
        Some(Box::new(self.take(chosen)))
    }
}
