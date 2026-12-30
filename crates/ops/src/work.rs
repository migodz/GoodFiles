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

    /// Splits off some of the items that failed in the last attempt, so that only they are tried
    /// again, or given up. `chosen` are their places in the last answer of [`Work::run`], in
    /// ascending order, and never all of them. `None` when the failures belong together, and can
    /// only be tried again all at once.
    fn split(&mut self, _chosen: &[usize]) -> Option<Box<dyn Work>> {
        None
    }
}

/// Takes the items with these places, in ascending order, out of a list. For [`Work::split`]
/// where the list has one item for each failure.
pub fn take_chosen<T>(items: &mut Vec<T>, chosen: &[usize]) -> Vec<T> {
    let mut taken = vec![];
    let mut kept = vec![];
    for (index, item) in std::mem::take(items).into_iter().enumerate() {
        let list = if chosen.binary_search(&index).is_ok() {
            &mut taken
        } else {
            &mut kept
        };
        list.push(item);
    }
    *items = kept;
    taken
}
