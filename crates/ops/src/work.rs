//! What all operations have in common.

use crate::control::Control;
use crate::disk::Disk;
use crate::effects::Recorder;
use crate::transfer::{Conflicts, Watch};
use gf_contracts::ErrorInfo;
use gf_runtime::Result;

/// What an operation works with. Everything that changes files of the user goes through these.
#[derive(Clone, Copy)]
pub struct Tools<'a> {
    pub disk: &'a dyn Disk,
    pub control: &'a Control,
    pub recorder: &'a dyn Recorder,
    pub watch: &'a dyn Watch,
    pub conflicts: &'a Conflicts,
}

/// One operation, from its start until nobody can try its failed items again.
pub trait Work: Send {
    /// Carries out everything the first time, and what failed the last time after that.
    ///
    /// Returns an error for each item that failed, with its path. Fails itself only when the
    /// operation as a whole is impossible, or was cancelled.
    fn run(&mut self, tools: &Tools<'_>) -> Result<Vec<ErrorInfo>>;
}
