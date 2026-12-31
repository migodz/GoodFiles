//! File operations that must not be interrupted by the end of the application.

use gf_contracts::TaskId;
use gf_contracts::ops::{OperationKind, OperationState, OperationStatus};
use std::collections::HashSet;
use std::sync::{Arc, Mutex, MutexGuard};

/// Follows `ops.statusChanged`.
#[derive(Clone, Default)]
pub struct Transfers(Arc<Mutex<HashSet<TaskId>>>);

impl Transfers {
    /// Answers whether this was the end of the last one.
    pub fn note(&self, status: &OperationStatus) -> bool {
        let reads_only = matches!(
            status.operation.kind,
            OperationKind::Checksum | OperationKind::Compare
        );
        let mut tasks = self.tasks();
        if reads_only || is_over(status.state) {
            tasks.remove(&status.task) && tasks.is_empty()
        } else {
            tasks.insert(status.task);
            false
        }
    }

    /// Whether ending now would leave one unfinished, also one that is paused or asks something.
    pub fn unfinished(&self) -> bool {
        !self.tasks().is_empty()
    }

    fn tasks(&self) -> MutexGuard<'_, HashSet<TaskId>> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }
}

fn is_over(state: OperationState) -> bool {
    match state {
        OperationState::Queued
        | OperationState::Preparing
        | OperationState::Running
        | OperationState::Paused
        | OperationState::NeedsDecision
        | OperationState::Verifying => false,
        OperationState::Done
        | OperationState::Partial
        | OperationState::Failed
        | OperationState::Cancelled => true,
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use serde_json::json;

    pub fn status(task: u32, kind: &str, state: &str) -> OperationStatus {
        serde_json::from_value(json!({
            "task": task,
            "operation": {
                "kind": kind, "origin": { "kind": "user" }, "source": null, "target": null, "sample": null
            },
            "step": "do", "state": state, "doneItems": 0, "totalItems": 1, "doneBytes": 0,
            "totalBytes": 1, "bytesPerSecond": 0, "remainingMs": null, "current": null,
            "conflicts": [], "failedItems": 0, "failures": [], "canUndo": false
        }))
        .unwrap()
    }

    #[test]
    fn an_operation_is_unfinished_until_it_reports_its_end() {
        let transfers = Transfers::default();
        for (first, last) in [
            ("queued", "done"),
            ("paused", "cancelled"),
            ("needsDecision", "failed"),
        ] {
            assert!(!transfers.note(&status(1, "copy", first)));
            assert!(!transfers.note(&status(2, "move", "running")));
            assert!(transfers.unfinished());
            assert!(!transfers.note(&status(1, "copy", last)));
            assert!(transfers.unfinished());
            assert!(transfers.note(&status(2, "move", "partial")));
            assert!(!transfers.unfinished());
            // Some report their end twice.
            assert!(!transfers.note(&status(2, "move", "partial")));
        }
        // Nothing is lost when this is interrupted.
        transfers.note(&status(3, "checksum", "running"));
        assert!(!transfers.unfinished());
    }
}
