//! What an operation did, in the form from which it can be undone.

use gf_contracts::ErrorCode;
use gf_runtime::Result;
use std::path::{Path, PathBuf};

/// One change that was made. Undoing goes through the effects from the last to the first; the
/// effects of undoing are themselves recorded, and undoing those is what redo does.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Effect {
    /// A file, link, or folder with everything inside, that was not there before. `source` is
    /// what it is a copy of.
    Created {
        path: PathBuf,
        source: Option<PathBuf>,
        stamp: Stamp,
    },
    /// Also between drives, where the item was copied and the original deleted. When parts of
    /// a folder could not be moved, `from` still exists with these parts.
    ///
    /// All moves of one operation are meant together: `from` is a path as it was before the
    /// operation, `to` one as it is after. So two moves can be an exchange of names, and what
    /// left a folder that was moved, too, has its old place in the old path of that folder.
    Moved {
        from: PathBuf,
        to: PathBuf,
        stamp: Stamp,
    },
    /// `bin` is the place in the recycle bin; empty while it is not known yet.
    Recycled { path: PathBuf, bin: PathBuf },
    Attributes {
        path: PathBuf,
        before: u32,
        after: u32,
    },
    /// An empty folder that was deleted, for example because its contents moved into another
    /// one. `path` is meant as it was before the operation, like `from` of a move.
    FolderRemoved { path: PathBuf, attributes: u32 },
    /// What had this path was lost for good to the item that has it now, so that one stays when
    /// the rest is undone. Nothing else is recorded about its arrival.
    Replaced { path: PathBuf },
}

/// Recognises whether an item is still as the operation left it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Stamp {
    /// Files and folders, the item itself included, but not what has an effect of its own in
    /// the same operation. 0 announces a new folder that is still to
    /// be filled.
    pub items: u64,
    pub bytes: u64,
    /// Sum over all items of a hash of path below the item, kind, size and date, so that the
    /// order does not matter. Folders count without a date, which changes with their contents
    /// and shows nothing more. For a folder that was moved on the same drive only the folder
    /// itself counts.
    pub digest: u128,
}

/// An item that leaves its place in the recycle bin for a while.
#[derive(Debug, Clone)]
pub struct Aside {
    pub place: PathBuf,
    /// The drive, if it has a number.
    pub volume: Option<u64>,
    /// What Windows notes beside the item, without which it is not shown in the bin.
    pub record: Option<Vec<u8>>,
}

/// Keeps the effects of one operation, so that they survive a crash or power failure.
///
/// The order is always: say what will happen, do it, say what happened. After a crash the
/// changes that were announced and not settled are compared with the disk.
///
/// An item whose only place is a temporary name must have been announced with that name before
/// it got it: everything else with the prefix counts as an unfinished copy.
pub trait Recorder: Send + Sync {
    /// Prefix of all temporary names of this operation. A name with this prefix belongs to
    /// GoodFiles and is deleted after a crash, unless an announced effect ends with it.
    fn prefix(&self) -> &str;

    /// Says that temporary names will appear in `folder`. Returns when that is stored durably.
    /// Not called for folders inside a new one that was announced: after a crash everything
    /// below such a folder is searched.
    fn staging(&self, folder: &Path) -> Result<()>;

    /// Announces changes. Returns when they are stored durably, with one number for each.
    ///
    /// A change can pass through a temporary name, which is given with it. There are three kinds:
    ///
    /// - The temporary name holds a copy that is complete and flushed. After a crash it gets
    ///   its final name if the item that it replaces is gone already, and is deleted otherwise.
    /// - A place in the recycle bin works in the same way, but nothing is deleted from there.
    /// - The item itself will wait under the temporary name, as when two files exchange their
    ///   names. That name does not exist yet, or comes from `names::waiting` and has the item
    ///   already. After a crash the item goes back to where it was.
    fn announce(&self, changes: &[(Effect, Option<PathBuf>)]) -> Result<Vec<u64>>;

    /// Settles announced changes: the final effect, or `None` when it did not happen.
    fn settle(&self, results: &[(u64, Option<Effect>)]) -> Result<()>;

    /// Says that something is about to be deleted for good, of which there is no record.
    fn erasing(&self) {}

    /// Marks effects that this operation undoes as taken back. Settling does that by itself
    /// for an opposite effect with the same paths, so this is only for all other cases.
    fn reversed(&self, _effects: &[u64]) -> Result<()> {
        Err(ErrorCode::Unsupported.into())
    }

    /// Says that only a part of a folder went back to its old place. `stamp` is that of what is
    /// still at the new one, so that the effect that moved it there can be undone again.
    fn kept(&self, _effect: u64, _stamp: Stamp) -> Result<()> {
        Err(ErrorCode::Unsupported.into())
    }

    /// Says that these items will leave their places in the recycle bin for those that
    /// [`crate::room::aside`] tells. Returns when that is stored durably. After a crash they go
    /// back.
    fn set_aside(&self, _places: &[Aside]) -> Result<()> {
        Err(ErrorCode::Unsupported.into())
    }

    /// Says that none of them is at such a place any more.
    fn nothing_aside(&self) -> Result<()> {
        Err(ErrorCode::Unsupported.into())
    }

    /// Replaces an effect that this operation undoes by several that amount to the same, so
    /// that they can be taken back one by one. Returns their numbers.
    fn refine(&self, _effect: u64, _parts: &[Effect]) -> Result<Vec<u64>> {
        Err(ErrorCode::Unsupported.into())
    }
}
