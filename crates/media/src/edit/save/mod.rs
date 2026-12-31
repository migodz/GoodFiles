//! Saves one picture. The order of the steps is what keeps the files of the user safe:
//!
//! 1. The file is opened, so that on Windows nobody writes to it until the end, and it is
//!    checked that it can be replaced and is the one that the user has seen.
//! 2. Its original is looked up. If it has none, its contents are copied beside the other
//!    originals and flushed to the disk.
//! 3. The picture is made from the original, in the separate process.
//! 4. The original, the edit and the exchange that is about to happen are noted in the
//!    database, durably. Up to here nothing in the folder of the user has changed.
//! 5. The new contents are written to a hidden file beside the old one and flushed.
//! 6. The file is compared once more with what was read, and the two are exchanged.
//! 7. The note about the exchange is removed.
//!
//! Whatever fails, the old file stays or is put back. After a crash, the note tells the next
//! start what is left to do, see [`Originals::recover`].

use super::change::combined;
use super::disk::{Beside, Contents, Exchanged, New, Prepared, Target, behind_links, failed};
use super::engine::size_after;
use super::isolated::{Looked, Made, Wanted};
use super::originals::{Kept, Originals, Part, Plan, Source, Spare, place_of};
use crate::location;
use gf_contracts::media::{EditChange, ImageEdit, ImageFormat, SaveMode};
use gf_contracts::{ErrorCode, ErrorInfo};
use gf_runtime::CancelToken;
use gf_worker::FilePath;
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::Duration;

/// Loses nothing that can be seen, also when it is done again and again: every edit starts
/// from the original.
const QUALITY: u8 = 95;
/// Pixels before and after the edits that are made at the same time. Each needs four bytes.
/// A larger picture is made alone.
const PIXELS_AT_ONCE: u64 = 256_000_000;
/// Between two looks at whether something was cancelled.
const LOOK: Duration = Duration::from_millis(50);

/// Reads and makes pictures. In the application, a separate process does it.
pub trait Painter: Send + Sync + 'static {
    fn look(&self, file: &Path, cancel: &CancelToken) -> Result<Looked, ErrorInfo>;
    fn make(&self, wanted: &Wanted, cancel: &CancelToken) -> Result<(Made, Vec<u8>), ErrorInfo>;
}

#[derive(Debug, Clone)]
pub enum Work {
    Apply {
        change: EditChange,
        mode: SaveMode,
        /// See `EditItem::version` and [`Seen`].
        version: Option<String>,
    },
    Convert {
        format: ImageFormat,
        quality: u8,
        keep_metadata: bool,
    },
    Restore {
        as_copy: bool,
        /// The same. Not looked at for copies, which change nothing.
        version: Option<String>,
    },
    Undo(Replaced),
}

/// What it takes to undo the exchange of a file.
#[derive(Clone)]
pub struct Replaced {
    path: PathBuf,
    before: Arc<Spare>,
    contents: Contents,
    modified: i64,
    /// The contents that the file has as long as nobody else changes it.
    after: Contents,
}

impl std::fmt::Debug for Replaced {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Replaced")
    }
}

/// Without paths, the file was already as it should be.
#[derive(Debug, Default)]
pub struct Saved {
    /// More than one only for copies of several originals.
    pub paths: Vec<PathBuf>,
    pub replaced: Option<Replaced>,
    /// Why there are not more copies.
    pub error: Option<ErrorInfo>,
}

impl From<ErrorInfo> for Saved {
    fn from(error: ErrorInfo) -> Self {
        Self {
            error: Some(error),
            ..Self::default()
        }
    }
}

impl Saved {
    fn copies(paths: Vec<PathBuf>) -> Self {
        Self {
            paths,
            ..Self::default()
        }
    }
}

pub struct Saver<P> {
    pub originals: Arc<Originals>,
    pub painter: P,
    places: Places,
    pixels: Pixels,
}

impl<P: Painter> Saver<P> {
    pub fn new(originals: Arc<Originals>, painter: P) -> Self {
        Self {
            originals,
            painter,
            places: Places::default(),
            pixels: Pixels::default(),
        }
    }

    pub fn save(&self, path: &Path, work: &Work, cancel: &CancelToken) -> Result<Saved, ErrorInfo> {
        cancel.check()?;
        // Two names of one file, such as a link and its target, do not get in each other's way.
        let place = behind_links(path).map_err(|error| failed(&error))?;
        let _place = self.places.take(place_of(&place), cancel)?;
        match work {
            Work::Apply {
                change,
                mode: SaveMode::Replace,
                version,
            } => self.replace(path, change, version.as_deref(), cancel),
            Work::Apply {
                change,
                mode: SaveMode::Copy { format },
                version,
            } => self.copy(path, change, *format, version.as_deref(), cancel),
            &Work::Convert {
                format,
                quality,
                keep_metadata,
            } => self.convert(path, format, quality, keep_metadata, cancel),
            Work::Restore { as_copy: true, .. } => self.restore_copies(path, cancel),
            Work::Restore { version, .. } => self.restore(path, version.as_deref(), cancel),
            Work::Undo(replaced) => self.undo(replaced, cancel),
        }
    }

    fn replace(
        &self,
        path: &Path,
        change: &EditChange,
        version: Option<&str>,
        cancel: &CancelToken,
    ) -> Result<Saved, ErrorInfo> {
        let mut file = Target::for_replacing(path)?;
        let seen = version.map(Seen::read);
        check_seen(path, seen.as_ref())?;
        let looked = self.painter.look(&file.path, cancel)?;
        let format = looked.format.filter(|_| looked.replaceable);
        let format = format.ok_or(ErrorCode::Unsupported)?;
        let kept = self.original_of(&mut file, cancel)?;
        if !matches!(change, EditChange::Turn { .. }) {
            check_start(seen.as_ref(), kept.as_ref().map(|(kept, _)| kept))?;
        }
        let before = kept.as_ref().and_then(|(kept, _)| kept.edit.clone());
        let edit = combined(&before.clone().unwrap_or_default(), change);
        if edit == before.clone().unwrap_or_default() {
            return Ok(Saved::default());
        }
        if let (Some((kept, contents)), Some(_)) = (&kept, &before) {
            if edit == ImageEdit::default() {
                return self.put_original(path, file, contents, kept, cancel);
            }
            check_sound(kept, cancel)?;
            let make = self.make(&kept.file, (kept.width, kept.height), edit.clone());
            let new = make(format, QUALITY, true, cancel)?;
            let spare = self.spare(&mut file, contents, cancel)?;
            let after = Contents::of(&new);
            let made = Some((Source::Kept(kept.id), &edit));
            let replaced = Replaced {
                path: path.to_owned(),
                before: spare,
                contents: *contents,
                modified: file.version.modified,
                after,
            };
            self.exchange(
                file,
                &New::Bytes(&new),
                None,
                (*contents, after),
                made,
                cancel,
            )?;
            return Ok(Saved {
                paths: vec![path.to_owned()],
                replaced: Some(replaced),
                error: None,
            });
        }
        let part = self.originals.new_part(&file.path)?;
        let contents = file.copy_to(&part, true, cancel)?;
        let part = Part {
            path: part,
            contents,
            modified: file.version.modified,
            width: looked.width,
            height: looked.height,
            previous: kept.map(|(kept, _)| kept.id),
        };
        let (source, original) = match self.originals.same_as(&file.path, &part, cancel)? {
            Some(kept) => (Source::Kept(kept.id), kept.file),
            None => {
                let path = part.path.clone();
                (Source::New(part), path)
            }
        };
        // Not from the file: what is made and what is kept are certainly the same picture.
        let make = self.make(&original, (looked.width, looked.height), edit.clone());
        let new = make(format, QUALITY, true, cancel)?;
        let after = Contents::of(&new);
        let modified = file.version.modified;
        let made = Some((source, &edit));
        let kept = self.exchange(
            file,
            &New::Bytes(&new),
            None,
            (contents, after),
            made,
            cancel,
        )?;
        Ok(Saved {
            paths: vec![path.to_owned()],
            replaced: Some(Replaced {
                path: path.to_owned(),
                before: Spare::kept(kept.unwrap_or(original)),
                contents,
                modified,
                after,
            }),
            error: None,
        })
    }

    /// The latest original of a file, and the contents that the file has now.
    fn original_of(
        &self,
        file: &mut Target,
        cancel: &CancelToken,
    ) -> Result<Option<(Kept, Contents)>, ErrorInfo> {
        if !self.originals.may_know(&file.path, file.version.size)? {
            return Ok(None);
        }
        let contents = file.contents(cancel)?;
        let kept = self.originals.find(&file.path, &contents)?;
        Ok(kept.map(|kept| (kept, contents)))
    }

    /// Makes a file from an original whose size is known.
    fn make(
        &self,
        original: &Path,
        (width, height): (u32, u32),
        edit: ImageEdit,
    ) -> impl FnOnce(ImageFormat, u8, bool, &CancelToken) -> Result<Vec<u8>, ErrorInfo> {
        move |format, quality, keep_metadata, cancel| {
            let after = size_after(width, height, &edit)?;
            let count = |(width, height)| u64::from(width) * u64::from(height);
            let pixels = count((width, height)) + count(after);
            let _pixels = self.pixels.take(pixels, cancel)?;
            let wanted = Wanted {
                file: FilePath::from(original),
                edit,
                format,
                quality,
                keep_metadata,
            };
            let (_, file) = self.painter.make(&wanted, cancel)?;
            // The process is not trusted. What it sends takes the place of a picture.
            match format_of(&file) == Some(format) {
                true => Ok(file),
                false => Err(ErrorCode::Corrupt.into()),
            }
        }
    }

    /// The contents of a file that is replaced although they are not an original.
    fn spare(
        &self,
        file: &mut Target,
        expected: &Contents,
        cancel: &CancelToken,
    ) -> Result<Arc<Spare>, ErrorInfo> {
        let path = self.originals.new_undo_file(&file.path)?;
        let contents = file.copy_to(&path, false, cancel)?;
        let spare = Spare::copy(path);
        match contents == *expected {
            true => Ok(spare),
            false => Err(ErrorCode::Changed.into()),
        }
    }

    /// Steps 4 to 7. Returns the original if it is a new one.
    fn exchange(
        &self,
        file: Target,
        new: &New,
        modified: Option<i64>,
        (before, after): (Contents, Contents),
        made: Option<(Source, &ImageEdit)>,
        cancel: &CancelToken,
    ) -> Result<Option<PathBuf>, ErrorInfo> {
        cancel.check()?;
        let path = file.path.clone();
        let beside = Beside::new(&path).ok_or(ErrorCode::Internal)?;
        let begun = self.originals.begin(Plan {
            path: &path,
            beside: &beside,
            before,
            after,
            made,
        })?;
        let prepared = Prepared::write(&beside.temporary, new, modified);
        let exchanged = match prepared.and_then(|new| cancel.check().map(|()| new)) {
            Ok(prepared) => prepared.exchange(file, &beside),
            Err(error) => Exchanged::No(error),
        };
        match exchanged {
            Exchanged::Yes => {
                self.originals.finish(&begun, &path, &beside);
                Ok(begun.original)
            }
            Exchanged::No(error) => {
                self.originals.abandon(&begun);
                Err(error)
            }
            Exchanged::Unclear(error) => Err(error),
        }
    }

    fn restore(
        &self,
        path: &Path,
        version: Option<&str>,
        cancel: &CancelToken,
    ) -> Result<Saved, ErrorInfo> {
        let mut file = Target::for_replacing(path)?;
        let seen = version.map(Seen::read);
        check_seen(path, seen.as_ref())?;
        let kept = self.original_of(&mut file, cancel)?;
        check_start(seen.as_ref(), kept.as_ref().map(|(kept, _)| kept))?;
        let Some((kept, contents)) = kept else {
            return Ok(Saved::default());
        };
        if kept.edit.is_none() {
            return Err(ErrorCode::Changed.into());
        }
        self.put_original(path, file, &contents, &kept, cancel)
    }

    fn put_original(
        &self,
        path: &Path,
        mut file: Target,
        contents: &Contents,
        kept: &Kept,
        cancel: &CancelToken,
    ) -> Result<Saved, ErrorInfo> {
        let spare = self.spare(&mut file, contents, cancel)?;
        let replaced = Replaced {
            path: path.to_owned(),
            before: spare,
            contents: *contents,
            modified: file.version.modified,
            after: kept.contents,
        };
        let new = New::Kept(&kept.file, kept.contents);
        let modified = Some(kept.modified);
        self.exchange(
            file,
            &new,
            modified,
            (*contents, kept.contents),
            None,
            cancel,
        )?;
        Ok(Saved {
            paths: vec![path.to_owned()],
            replaced: Some(replaced),
            error: None,
        })
    }

    fn undo(&self, change: &Replaced, cancel: &CancelToken) -> Result<Saved, ErrorInfo> {
        let mut file = Target::for_replacing(&change.path)?;
        if file.version.size != change.after.length {
            return Err(ErrorCode::Changed.into());
        }
        let replaced = Replaced {
            path: change.path.clone(),
            before: self.spare(&mut file, &change.after, cancel)?,
            contents: change.after,
            modified: file.version.modified,
            after: change.contents,
        };
        let new = New::Kept(&change.before.path, change.contents);
        let modified = Some(change.modified);
        self.exchange(
            file,
            &new,
            modified,
            (change.after, change.contents),
            None,
            cancel,
        )?;
        Ok(Saved {
            paths: vec![change.path.clone()],
            replaced: Some(replaced),
            error: None,
        })
    }

    /// The picture as it was, with the edit that it has.
    fn original_and_edit(
        &self,
        file: &mut Target,
        cancel: &CancelToken,
    ) -> Result<(PathBuf, Option<Kept>), ErrorInfo> {
        let kept = self.original_of(file, cancel)?;
        let kept = kept.filter(|(kept, _)| kept.edit.is_some());
        Ok(match kept {
            Some((kept, _)) => {
                check_sound(&kept, cancel)?;
                (kept.file.clone(), Some(kept))
            }
            None => (file.path.clone(), None),
        })
    }

    fn copy(
        &self,
        path: &Path,
        change: &EditChange,
        format: Option<ImageFormat>,
        version: Option<&str>,
        cancel: &CancelToken,
    ) -> Result<Saved, ErrorInfo> {
        let mut file = Target::for_reading(path)?;
        let seen = version.map(Seen::read);
        check_seen(path, seen.as_ref())?;
        let looked = self.painter.look(&file.path, cancel)?;
        let (original, kept) = self.original_and_edit(&mut file, cancel)?;
        if !matches!(change, EditChange::Turn { .. }) {
            check_start(seen.as_ref(), kept.as_ref())?;
        }
        let before = kept.as_ref().and_then(|kept| kept.edit.clone());
        let edit = combined(&before.unwrap_or_default(), change);
        let format = format.or(looked.format).unwrap_or(ImageFormat::Jpeg);
        let name = named(path, format);
        if edit == ImageEdit::default() && looked.format == Some(format) {
            // Exactly the same instead of the same again.
            let (contents, modified) = match &kept {
                Some(kept) => (kept.contents, kept.modified),
                None => (file.contents(cancel)?, file.version.modified),
            };
            let new = New::Kept(&original, contents);
            let copy = self.place(&name, &new, Some(modified), cancel)?;
            return Ok(Saved::copies(vec![copy]));
        }
        let size = match &kept {
            Some(kept) => (kept.width, kept.height),
            None => (looked.width, looked.height),
        };
        let new = self.make(&original, size, edit)(format, QUALITY, true, cancel)?;
        file.check_unchanged()?;
        let copy = self.place(&name, &New::Bytes(&new), None, cancel)?;
        Ok(Saved::copies(vec![copy]))
    }

    fn convert(
        &self,
        path: &Path,
        format: ImageFormat,
        quality: u8,
        keep_metadata: bool,
        cancel: &CancelToken,
    ) -> Result<Saved, ErrorInfo> {
        let mut file = Target::for_reading(path)?;
        let (original, kept) = self.original_and_edit(&mut file, cancel)?;
        let (size, edit) = match kept {
            Some(kept) => ((kept.width, kept.height), kept.edit.unwrap_or_default()),
            None => {
                let looked = self.painter.look(&file.path, cancel)?;
                ((looked.width, looked.height), ImageEdit::default())
            }
        };
        let new = self.make(&original, size, edit)(format, quality, keep_metadata, cancel)?;
        file.check_unchanged()?;
        let name = named(path, format);
        let copy = self.place(&name, &New::Bytes(&new), None, cancel)?;
        Ok(Saved::copies(vec![copy]))
    }

    /// The latest one first. What was saved before a failure stays, as after cancelling.
    fn restore_copies(&self, path: &Path, cancel: &CancelToken) -> Result<Saved, ErrorInfo> {
        let mut file = Target::for_reading(path)?;
        let Some((latest, _)) = self.original_of(&mut file, cancel)? else {
            return Ok(Saved::default());
        };
        let mut copies = vec![];
        for kept in self.originals.chain(&file.path, latest)? {
            // The file may have got another name since, but its format is still the same.
            let new = New::Kept(&kept.file, kept.contents);
            let copy = self.place(path, &new, Some(kept.modified), cancel);
            match copy {
                Ok(copy) => copies.push(copy),
                Err(error) if copies.is_empty() => return Err(error),
                Err(error) => {
                    return Ok(Saved {
                        error: Some(error),
                        ..Saved::copies(copies)
                    });
                }
            }
        }
        Ok(Saved::copies(copies))
    }

    /// A new file with this name or one that follows it.
    fn place(
        &self,
        name: &Path,
        new: &New,
        modified: Option<i64>,
        cancel: &CancelToken,
    ) -> Result<PathBuf, ErrorInfo> {
        cancel.check()?;
        let beside = Beside::new(name).ok_or(ErrorCode::Internal)?;
        // Only for cleaning up, so a copy does not depend on it.
        let begun = self.originals.begin_copy(name, &beside).ok();
        let prepared = Prepared::write(&beside.temporary, new, modified);
        let placed = prepared.and_then(|new| {
            cancel.check()?;
            new.place(name)
        });
        if let Some(begun) = &begun {
            self.originals.end_copy(begun);
        }
        placed
    }
}

/// Fails with `corrupt` for an original that the disk has damaged. A picture made of it must
/// not take the place of a good one.
fn check_sound(kept: &Kept, cancel: &CancelToken) -> Result<(), ErrorInfo> {
    let contents = Target::for_reading(&kept.file)?.contents(cancel)?;
    match contents == kept.contents {
        true => Ok(()),
        false => Err(ErrorCode::Corrupt.into()),
    }
}

/// What `Previewed::version` says about a picture. When an edit starts from the original that
/// is kept, it names that as well: without it, the same edit would be made of the picture that
/// has it already.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Seen<'a> {
    /// See `Found::stamp`.
    pub stamp: &'a str,
    pub original: Option<i64>,
}

impl<'a> Seen<'a> {
    pub fn write(stamp: &str, original: Option<i64>) -> String {
        match original {
            Some(original) => format!("{stamp}-{original}"),
            None => stamp.to_owned(),
        }
    }

    fn read(version: &'a str) -> Self {
        let parts = version.split_once('-');
        let both = parts.and_then(|(stamp, original)| Some((stamp, original.parse().ok()?)));
        match both {
            Some((stamp, original)) => Self {
                stamp,
                original: Some(original),
            },
            // One that makes no sense does not fit to any file.
            None => Self {
                stamp: version,
                original: None,
            },
        }
    }
}

fn check_seen(path: &Path, seen: Option<&Seen>) -> Result<(), ErrorInfo> {
    let Some(seen) = seen else {
        return Ok(());
    };
    match location::look(path, &|| {})?.stamp() == seen.stamp {
        true => Ok(()),
        false => Err(ErrorCode::Changed.into()),
    }
}

/// Fails with `changed` when the edit that the user has seen starts from something else than
/// it would now, such as after the originals were cleared.
fn check_start(seen: Option<&Seen>, kept: Option<&Kept>) -> Result<(), ErrorInfo> {
    match seen {
        Some(seen) if seen.original != kept.and_then(Kept::start) => Err(ErrorCode::Changed.into()),
        _ => Ok(()),
    }
}

fn format_of(file: &[u8]) -> Option<ImageFormat> {
    match file {
        [0xFF, 0xD8, 0xFF, ..] => Some(ImageFormat::Jpeg),
        [0x89, b'P', b'N', b'G', ..] => Some(ImageFormat::Png),
        [b'I', b'I', 42, 0, ..] | [b'M', b'M', 0, 42, ..] => Some(ImageFormat::Tiff),
        _ => None,
    }
}

/// With an extension that suits the format.
fn named(path: &Path, format: ImageFormat) -> PathBuf {
    let suiting: &[&str] = match format {
        ImageFormat::Jpeg => &["jpg", "jpeg", "jpe", "jfif"],
        ImageFormat::Png => &["png"],
        ImageFormat::Tiff => &["tif", "tiff"],
    };
    let extension = path.extension().and_then(|text| text.to_str());
    let suits = |own: &str| suiting.iter().any(|one| one.eq_ignore_ascii_case(own));
    match extension.is_some_and(suits) {
        true => path.to_owned(),
        false => path.with_extension(suiting[0]),
    }
}

/// Files that somebody works on.
#[derive(Default)]
struct Places {
    taken: Mutex<HashSet<String>>,
    freed: Condvar,
}

struct Taken<'a>(&'a Places, String);

impl Places {
    fn lock(&self) -> MutexGuard<'_, HashSet<String>> {
        self.taken.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn take(&self, place: String, cancel: &CancelToken) -> Result<Taken<'_>, ErrorInfo> {
        let mut taken = self.lock();
        while !taken.insert(place.clone()) {
            cancel.check()?;
            let waited = self.freed.wait_timeout(taken, LOOK);
            (taken, _) = waited.unwrap_or_else(|e| e.into_inner());
        }
        Ok(Taken(self, place))
    }
}

impl Drop for Taken<'_> {
    fn drop(&mut self) {
        self.0.lock().remove(&self.1);
        self.0.freed.notify_all();
    }
}

/// Pixels that are in memory.
#[derive(Default)]
struct Pixels {
    used: Mutex<u64>,
    freed: Condvar,
}

struct Used<'a>(&'a Pixels, u64);

impl Pixels {
    fn lock(&self) -> MutexGuard<'_, u64> {
        self.used.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn take(&self, pixels: u64, cancel: &CancelToken) -> Result<Used<'_>, ErrorInfo> {
        let mut used = self.lock();
        while *used > 0 && *used + pixels > PIXELS_AT_ONCE {
            cancel.check()?;
            let waited = self.freed.wait_timeout(used, LOOK);
            (used, _) = waited.unwrap_or_else(|e| e.into_inner());
        }
        *used += pixels;
        Ok(Used(self, pixels))
    }
}

impl Drop for Used<'_> {
    fn drop(&mut self) {
        *self.0.lock() -= self.1;
        self.0.freed.notify_all();
    }
}

#[cfg(test)]
mod tests;
