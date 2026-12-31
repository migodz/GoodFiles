//! What the interface sees of the journal.

use super::store::{self, COLUMNS};
use super::{AGAIN, DO, End, HAS_EFFECTS, Journal, SETTLED, number, select, summary};
use crate::effects::Effect;
use crate::paths;
use gf_contracts::ops::{
    Journal as Entries, JournalChange, JournalChanges, JournalChangesQuery, JournalEntry,
    JournalPart, JournalQuery, OperationState,
};
use gf_runtime::Result;
use rusqlite::params;
use std::path::PathBuf;

/// Largest answer to one query of the interface.
const PAGE: u32 = 200;

impl Journal {
    /// Finished operations, the latest first.
    pub fn entries(&self, query: &JournalQuery) -> Result<Entries> {
        let before = query.before.as_deref().map_or(Ok(i64::MAX), number)?;
        let part = match query.part {
            JournalPart::All => "o.empty = 0",
            JournalPart::Automated => "o.empty = 0 AND o.automated = 1",
            JournalPart::Transfers => "o.transfer = 1 AND o.hidden = 0",
        };
        let entries = self.0.read(|db| {
            select(
                db,
                &format!(
                    "SELECT o.id, o.at_ms, o.summary, o.items, o.undone,
                 o.undone = 0 AND o.passed = 0 AND o.binless = 0 AND {SETTLED} AND {HAS_EFFECTS},
                 o.outcome, o.verified, o.bytes, o.skipped
                 FROM operations o WHERE o.step = 0 AND o.state != 0 AND o.id < ?1 AND {part}
                 ORDER BY o.id DESC LIMIT ?2"
                ),
                params![before, query.limit.min(PAGE)],
                |row| {
                    let items = row.get(3)?;
                    Ok(JournalEntry {
                        id: row.get::<_, i64>(0)?.to_string(),
                        at_ms: row.get(1)?,
                        operation: summary(row.get_ref(2)?.as_str()?)?,
                        state: state(row.get(6)?, items),
                        verified: row.get(7)?,
                        bytes: row.get::<_, i64>(8)? as f64,
                        items,
                        skipped_items: row.get(9)?,
                        undone: row.get(4)?,
                        can_undo: row.get(5)?,
                    })
                },
            )
        })?;
        Ok(Entries { entries })
    }

    /// What an entry did when it was made, item by item, with what succeeded only at another
    /// attempt.
    pub fn changes(&self, query: &JournalChangesQuery) -> Result<JournalChanges> {
        let changes = self.0.read(|db| {
            select(
                db,
                &format!(
                    "SELECT {COLUMNS} FROM operations p CROSS JOIN effects e ON e.operation = p.id
                     WHERE p.entry = ?1 AND p.step IN (?4, ?5) AND e.settled = 1
                     ORDER BY p.id, e.id LIMIT ?2 OFFSET ?3"
                ),
                params![
                    number(&query.entry)?,
                    query.limit.min(PAGE),
                    query.offset,
                    DO,
                    AGAIN
                ],
                |row| store::effect(row, 0),
            )
        })?;
        let change = |before: Option<&PathBuf>, after: Option<&PathBuf>| JournalChange {
            before: before.map(|path| paths::shown(path)),
            after: after.map(|path| paths::shown(path)),
        };
        let changes = changes.iter().map(|effect| match effect {
            Effect::Created { path, .. } => change(None, Some(path)),
            Effect::Moved { from, to, .. } => change(Some(from), Some(to)),
            Effect::Recycled { path, .. } | Effect::FolderRemoved { path, .. } => {
                change(Some(path), None)
            }
            Effect::Attributes { path, .. } | Effect::Replaced { path } => {
                change(Some(path), Some(path))
            }
        });
        Ok(JournalChanges {
            changes: changes.collect(),
        })
    }
}

fn state(outcome: i64, items: u32) -> OperationState {
    const DONE: i64 = End::Done as i64;
    const PARTIAL: i64 = End::Partial as i64;
    const CANCELLED: i64 = End::Cancelled as i64;
    const INTERRUPTED: i64 = End::Interrupted as i64;
    match outcome {
        DONE => OperationState::Done,
        PARTIAL => OperationState::Partial,
        CANCELLED => OperationState::Cancelled,
        INTERRUPTED if items > 0 => OperationState::Partial,
        _ => OperationState::Failed,
    }
}
