//! Counts items with everything inside, for the properties.

use crate::folder::{Entry, entries, in_folders};
use crate::items;
use crate::native::{self, Handle, only_online, verbatim};
use gf_contracts::Empty;
use gf_contracts::shell::{Measure, Measured, StopMeasuring};
use gf_runtime::{Builder, CancelToken, Context, WindowId};
use std::collections::{HashMap, HashSet};
use std::ops::ControlFlow;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::Duration;
use windows::Win32::Foundation::{
    ERROR_FILE_NOT_FOUND, ERROR_PATH_NOT_FOUND, GetLastError, MAX_PATH,
};
use windows::Win32::Storage::FileSystem::{
    BY_HANDLE_FILE_INFORMATION, FILE_ATTRIBUTE_COMPRESSED, FILE_ATTRIBUTE_DIRECTORY,
    FILE_ATTRIBUTE_SPARSE_FILE, FILE_FLAG_OPEN_REPARSE_POINT, FILE_STANDARD_INFO, FileStandardInfo,
    FindClose, FindExInfoBasic, FindExSearchNameMatch, FindFirstFileExW, GetCompressedFileSizeW,
    GetFileInformationByHandle, GetFileInformationByHandleEx, GetVolumeInformationW,
    GetVolumePathNameW, INVALID_FILE_SIZE, WIN32_FIND_DATAW,
};
use windows::core::PCWSTR;

/// Between two `shell.measured`.
const REPORT: Duration = Duration::from_millis(200);
/// How soon a request to stop is noticed.
const NOTICE: Duration = Duration::from_millis(50);
/// Commands that share it keep their order, so that a stop never overtakes its start.
const LANE: &str = "shell.measure";

/// The measurements that run.
#[derive(Default)]
pub struct Measures {
    running: Mutex<Running>,
    started: AtomicU64,
}

/// By window and the number that the interface chose, with a number of our own: the interface
/// may use its one again.
type Running = HashMap<(WindowId, u32), (u64, CancelToken)>;

impl Measures {
    pub fn register(self: &Arc<Self>, builder: &mut Builder) {
        let this = self.clone();
        builder.ordered::<Measure>(
            LANE,
            |_| 0,
            move |context, params| {
                let paths = items::paths(context, &params.items)?;
                this.start(context, params.measure, paths);
                Ok(Empty {})
            },
        );
        let this = self.clone();
        builder.ordered::<StopMeasuring>(
            LANE,
            |_| 0,
            move |context, params| {
                if let Some((_, cancel)) = this.lock().get(&(context.window(), params.measure)) {
                    cancel.cancel();
                }
                Ok(Empty {})
            },
        );
    }

    pub fn window_closed(&self, window: WindowId) {
        for ((of, _), (_, cancel)) in self.lock().iter() {
            if *of == window {
                cancel.cancel();
            }
        }
    }

    pub fn stop(&self) {
        self.lock().values().for_each(|(_, cancel)| cancel.cancel());
    }

    fn lock(&self) -> MutexGuard<'_, Running> {
        self.running.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn start(self: &Arc<Self>, context: &Context, measure: u32, paths: Vec<PathBuf>) {
        let key = (context.window(), measure);
        let cancel = CancelToken::new();
        let number = self.started.fetch_add(1, Ordering::Relaxed);
        if let Some((_, before)) = self.lock().insert(key, (number, cancel.clone())) {
            before.cancel();
        }
        // The window may have closed before it was entered.
        if context.window_closed() {
            cancel.cancel();
        }
        let (this, context) = (self.clone(), context.clone());
        std::thread::spawn(move || {
            count(paths, &cancel, |sums, finished| {
                if finished {
                    // Before the last event, after which the number may be used again.
                    let mut running = this.lock();
                    if running.get(&key).is_some_and(|(now, _)| *now == number) {
                        running.remove(&key);
                    }
                }
                context.emit_to_window(Measured {
                    measure,
                    finished,
                    ..sums
                });
            });
        });
    }
}

#[derive(Default)]
struct Sums {
    files: AtomicU64,
    folders: AtomicU64,
    bytes: AtomicU64,
    allocated: AtomicU64,
    unreadable: AtomicU32,
}

impl Sums {
    fn add(&self, sums: &Part) {
        self.files.fetch_add(sums.files, Ordering::Relaxed);
        self.folders.fetch_add(sums.folders, Ordering::Relaxed);
        self.bytes.fetch_add(sums.bytes, Ordering::Relaxed);
        self.allocated.fetch_add(sums.allocated, Ordering::Relaxed);
    }

    fn now(&self) -> Measured {
        Measured {
            measure: 0,
            files: self.files.load(Ordering::Relaxed) as f64,
            folders: self.folders.load(Ordering::Relaxed) as f64,
            bytes: self.bytes.load(Ordering::Relaxed) as f64,
            allocated_bytes: self.allocated.load(Ordering::Relaxed) as f64,
            unreadable: self.unreadable.load(Ordering::Relaxed),
            finished: false,
        }
    }
}

#[derive(Default)]
struct Part {
    files: u64,
    folders: u64,
    bytes: u64,
    allocated: u64,
}

impl Part {
    fn add(&mut self, file: &Path, entry: &Entry, seen: Option<&Seen>) {
        self.files += 1;
        if seen.is_none_or(|seen| seen.first(entry.number)) {
            self.bytes += entry.size;
            self.allocated += on_disk(file, entry);
        }
    }

    /// A folder with a million files reports as well while it is read.
    fn is_full(&self) -> bool {
        self.files + self.folders >= 4096
    }
}

enum Work {
    /// Everything that was asked for.
    Items(Vec<PathBuf>),
    /// One of them. It is not known yet what it is.
    Item(PathBuf),
    Folder(PathBuf, Option<Arc<Seen>>),
}

/// The files of a volume that were counted. A file can have several names, called hard links,
/// but takes its space only once, so the sums have its size once. File Explorer adds it for
/// every name and shows more than the disk holds. The number of files is the same in both: it
/// tells how many names there are, as the list shows them.
///
/// Windows tells how many names a file has only to those who open it, which would take minutes
/// for a million files. Its number comes for free with the folder. So the numbers of all files
/// are kept, about 20 MB for a million, until the end of the measurement, and only on volumes
/// that know hard links.
#[derive(Default)]
struct Seen([Mutex<HashSet<u64>>; 16]);

impl Seen {
    /// Whether this is the first name of the file. A file without a number counts every time.
    fn first(&self, number: Option<u64>) -> bool {
        let Some(number) = number else { return true };
        // Divided, so that the threads seldom wait for each other.
        let part = &self.0[(number % 16) as usize];
        part.lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(number)
    }
}

/// By the serial numbers of the volumes.
#[derive(Default)]
struct Volumes(Mutex<HashMap<u32, Arc<Seen>>>);

impl Volumes {
    fn seen(&self, serial: u32) -> Arc<Seen> {
        let mut volumes = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        volumes.entry(serial).or_default().clone()
    }

    /// `None` for a volume on which every file has one name.
    fn seen_from(&self, folder: &Path) -> Option<Arc<Seen>> {
        const FILE_SUPPORTS_HARD_LINKS: u32 = 0x0040_0000;
        let mut volume = [0; MAX_PATH as usize + 1];
        let (mut serial, mut flags) = (0, 0);
        // SAFETY: the texts and the targets live until the calls return.
        unsafe {
            GetVolumePathNameW(&verbatim(folder), &mut volume)
                .and_then(|()| {
                    let volume = PCWSTR(volume.as_ptr());
                    let (serial, flags) = (Some(&raw mut serial), Some(&raw mut flags));
                    GetVolumeInformationW(volume, None, serial, None, flags, None)
                })
                .ok()?;
        }
        let known = flags & FILE_SUPPORTS_HARD_LINKS != 0;
        // Wine has hard links and does not say so.
        #[cfg(test)]
        let known = known || crate::testing::on_wine();
        known.then(|| self.seen(serial))
    }
}

/// Work for the threads. A folder adds the ones inside it; everything is done when nothing
/// waits and no thread is at work.
struct Queue {
    state: Mutex<Waiting>,
    changed: Condvar,
}

struct Waiting {
    work: Vec<Work>,
    busy: usize,
    done: bool,
}

impl Queue {
    fn lock(&self) -> MutexGuard<'_, Waiting> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn next(&self) -> Option<Work> {
        let mut state = self.lock();
        loop {
            if state.done {
                return None;
            }
            if let Some(work) = state.work.pop() {
                state.busy += 1;
                return Some(work);
            }
            state = self
                .changed
                .wait(state)
                .unwrap_or_else(PoisonError::into_inner);
        }
    }

    fn finished_one(&self, more: Vec<Work>) {
        let mut state = self.lock();
        state.busy -= 1;
        state.work.extend(more);
        state.done |= state.busy == 0 && state.work.is_empty();
        drop(state);
        self.changed.notify_all();
    }
}

/// Reports several times a second, and at once when `cancel` is set: a thread that waits for a
/// server which does not answer is then left alone and ends by itself.
fn count(paths: Vec<PathBuf>, cancel: &CancelToken, mut report: impl FnMut(Measured, bool)) {
    let sums = Arc::new(Sums::default());
    let volumes = Arc::new(Volumes::default());
    let queue = Arc::new(Queue {
        state: Mutex::new(Waiting {
            work: vec![Work::Items(paths)],
            busy: 0,
            done: false,
        }),
        changed: Condvar::new(),
    });
    let threads = std::thread::available_parallelism().map_or(4, |count| count.get().clamp(2, 8));
    for _ in 0..threads {
        let (queue, sums, cancel) = (queue.clone(), sums.clone(), cancel.clone());
        let volumes = volumes.clone();
        std::thread::spawn(move || {
            while let Some(work) = queue.next() {
                let more = visit(work, &sums, &volumes, &cancel);
                queue.finished_one(more);
            }
        });
    }
    let mut waited = Duration::ZERO;
    loop {
        let state = queue.lock();
        let (mut state, _) = queue
            .changed
            .wait_timeout_while(state, NOTICE, |state| !state.done)
            .unwrap_or_else(PoisonError::into_inner);
        if cancel.is_cancelled() {
            state.done = true;
            state.work.clear();
        }
        let done = state.done;
        drop(state);
        if done {
            queue.changed.notify_all();
            report(sums.now(), true);
            return;
        }
        waited += NOTICE;
        if waited >= REPORT {
            waited = Duration::ZERO;
            report(sums.now(), false);
        }
    }
}

/// An item inside another one that is counted as well would count twice.
fn outermost(mut paths: Vec<PathBuf>, cancel: &CancelToken) -> Vec<PathBuf> {
    let going = || !cancel.is_cancelled();
    let all: HashSet<_> = paths.iter().take_while(|_| going()).cloned().collect();
    let mut seen = HashSet::new();
    paths.retain(|path| {
        going()
            && !path.ancestors().skip(1).any(|folder| all.contains(folder))
            && seen.insert(path.clone())
    });
    paths
}

/// Does a piece of work, and answers with what it brings up.
fn visit(work: Work, sums: &Sums, volumes: &Volumes, cancel: &CancelToken) -> Vec<Work> {
    if cancel.is_cancelled() {
        return Vec::new();
    }
    let (folder, seen) = match work {
        Work::Items(paths) => {
            return items_of(outermost(paths, cancel), sums, volumes, cancel);
        }
        Work::Folder(path, seen) => (path, seen),
        Work::Item(path) => match item(&path) {
            Ok(entry) if entry.link && entry.folder => return Vec::new(),
            Ok(entry) if entry.folder => {
                let seen = volumes.seen_from(&path);
                (path, seen)
            }
            Ok(mut entry) => {
                let mut part = Part {
                    files: 1,
                    ..Part::default()
                };
                let itself = Itself::of(&path);
                entry.allocated = itself.as_ref().map(|itself| itself.allocated);
                let other_name = itself
                    .and_then(|itself| itself.several_names)
                    .is_some_and(|(volume, number)| !volumes.seen(volume).first(Some(number)));
                if !other_name {
                    part.bytes = entry.size;
                    part.allocated = on_disk(&path, &entry);
                }
                sums.add(&part);
                return Vec::new();
            }
            Err(_) => {
                sums.unreadable.fetch_add(1, Ordering::Relaxed);
                return Vec::new();
            }
        },
    };
    let mut more = Vec::new();
    let mut part = Part::default();
    let read = entries(&folder, cancel, |entry| {
        if entry.folder {
            part.folders += 1;
            if !entry.link {
                more.push(Work::Folder(folder.join(&entry.name), seen.clone()));
            }
        } else {
            part.add(&folder.join(&entry.name), &entry, seen.as_deref());
        }
        if part.is_full() {
            sums.add(&std::mem::take(&mut part));
        }
        ControlFlow::Continue(())
    });
    sums.add(&part);
    if let Err(error) = read
        && error.code() != ERROR_PATH_NOT_FOUND.to_hresult()
        && error.code() != ERROR_FILE_NOT_FOUND.to_hresult()
    {
        sums.unreadable.fetch_add(1, Ordering::Relaxed);
    }
    more
}

/// Items of one folder come with the folder; the others are left to the threads.
fn items_of(
    paths: Vec<PathBuf>,
    sums: &Sums,
    volumes: &Volumes,
    cancel: &CancelToken,
) -> Vec<Work> {
    let mut more = Vec::new();
    let mut part = Part::default();
    let mut place: Option<(PathBuf, Option<Arc<Seen>>)> = None;
    let others = in_folders(&paths, cancel, |path, entry| {
        let folder = path.parent().unwrap_or(path);
        let seen = match &place {
            Some((known, seen)) if known == folder => seen.clone(),
            _ => {
                let seen = volumes.seen_from(folder);
                place = Some((folder.to_owned(), seen.clone()));
                seen
            }
        };
        if !entry.folder {
            part.add(path, &entry, seen.as_deref());
        } else if !entry.link {
            more.push(Work::Folder(path.to_owned(), seen));
        }
        if part.is_full() {
            sums.add(&std::mem::take(&mut part));
        }
        ControlFlow::Continue(())
    });
    sums.add(&part);
    if let Ok(ControlFlow::Continue(others)) = others {
        more.extend(others.into_iter().map(|path| Work::Item(path.to_owned())));
    }
    more
}

/// Space on the disk. The entry in the folder is right for ordinary files; the others are asked
/// themselves, which downloads nothing.
fn on_disk(path: &Path, entry: &Entry) -> u64 {
    let special = FILE_ATTRIBUTE_COMPRESSED | FILE_ATTRIBUTE_SPARSE_FILE;
    if let Some(allocated) = entry.allocated
        && entry.attributes & special.0 == 0
        && !only_online(entry.attributes)
    {
        return allocated;
    }
    let mut high = 0;
    // SAFETY: the text and `high` live until the call returns; the error is read right after.
    let (low, error) = unsafe {
        (
            GetCompressedFileSizeW(&verbatim(path), Some(&mut high)),
            GetLastError(),
        )
    };
    if low == INVALID_FILE_SIZE && error.is_err() {
        return entry.allocated.unwrap_or(entry.size);
    }
    u64::from(high) << 32 | u64::from(low)
}

/// What an item is, without following it.
fn item(path: &Path) -> windows::core::Result<Entry> {
    if native::whole_drive(path).is_some() || path.parent().is_none() {
        return Ok(Entry::new(FILE_ATTRIBUTE_DIRECTORY.0, 0));
    }
    let mut found = WIN32_FIND_DATAW::default();
    // SAFETY: the text and `found` live until the call returns; the handle is closed once.
    unsafe {
        let handle = FindFirstFileExW(
            // Without a backslash at the end, which would ask for the contents.
            &verbatim(path.components().as_path()),
            FindExInfoBasic,
            (&raw mut found).cast(),
            FindExSearchNameMatch,
            None,
            Default::default(),
        )?;
        let _ = FindClose(handle);
    }
    Ok(Entry {
        size: u64::from(found.nFileSizeHigh) << 32 | u64::from(found.nFileSizeLow),
        ..Entry::new(found.dwFileAttributes, found.dwReserved0)
    })
}

/// What only the file itself says.
struct Itself {
    allocated: u64,
    /// Serial number of the volume and number of a file that has more than one name.
    several_names: Option<(u32, u64)>,
}

impl Itself {
    fn of(path: &Path) -> Option<Self> {
        let handle = Handle::open(&verbatim(path), 0, FILE_FLAG_OPEN_REPARSE_POINT).ok()?;
        let mut info = FILE_STANDARD_INFO::default();
        // SAFETY: `info` lives until the call returns and has the size that is given.
        unsafe {
            GetFileInformationByHandleEx(
                handle.0,
                FileStandardInfo,
                (&raw mut info).cast(),
                size_of::<FILE_STANDARD_INFO>() as u32,
            )
        }
        .ok()?;
        let number = || {
            let mut info = BY_HANDLE_FILE_INFORMATION::default();
            // SAFETY: `info` lives until the call returns.
            unsafe { GetFileInformationByHandle(handle.0, &mut info) }.ok()?;
            let number = u64::from(info.nFileIndexHigh) << 32 | u64::from(info.nFileIndexLow);
            Some((info.dwVolumeSerialNumber, number))
        };
        Some(Self {
            allocated: info.AllocationSize.max(0).cast_unsigned(),
            several_names: (info.NumberOfLinks > 1).then(number).flatten(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{Folder, NoWindow, on_wine, windows_only};
    use gf_contracts::shell::StopMeasure;
    use gf_runtime::Module;
    use std::ffi::OsString;
    use std::os::windows::ffi::OsStringExt;
    use std::time::Instant;

    fn measured(paths: Vec<PathBuf>) -> Measured {
        let mut last = None;
        count(paths, &CancelToken::new(), |sums, finished| {
            if finished {
                assert!(last.replace(sums).is_none(), "finished twice");
            }
        });
        last.unwrap()
    }

    #[test]
    fn everything_inside_is_counted_and_the_items_themselves_are_not_folders() {
        let folder = Folder::new("measure");
        folder.file("a.txt", &[1; 10]);
        folder.file("资料\\b.txt", &[1; 5000]);
        folder.file("资料\\空\\c.txt", b"");
        let one = folder.file("单独.bin", &[1; 7]);
        let sums = measured(vec![folder.path().to_owned()]);
        assert_eq!((sums.files, sums.folders, sums.bytes), (4.0, 2.0, 5017.0));
        assert_eq!(sums.unreadable, 0);
        assert!(sums.allocated_bytes > 0.0);
        let sums = measured(vec![one.clone(), one]);
        assert_eq!((sums.files, sums.folders, sums.bytes), (1.0, 0.0, 7.0));
    }

    #[test]
    fn long_paths_and_names_that_are_no_text_are_counted() {
        let folder = Folder::new("measure-names");
        folder.long_file();
        // Wine cannot store such a name.
        let broken = [0xD800, u16::from(b'a')];
        let broken = if on_wine() { &broken[1..] } else { &broken };
        std::fs::write(folder.path().join(OsString::from_wide(broken)), b"xyz").unwrap();
        let sums = measured(vec![folder.path().to_owned()]);
        assert_eq!((sums.files, sums.unreadable), (2.0, 0));
    }

    #[test]
    fn an_item_that_is_gone_makes_the_sums_too_small() {
        let folder = Folder::new("measure-gone");
        let sums = measured(vec![folder.path().join("没有")]);
        assert_eq!((sums.files, sums.unreadable), (0.0, 1));
    }

    #[test]
    fn stopping_ends_a_measurement_soon() {
        let folder = Folder::new("measure-stop");
        for i in 0..200 {
            folder.file(&format!("{i}\\a.txt"), b"1");
        }
        let cancel = CancelToken::new();
        cancel.cancel();
        let start = Instant::now();
        let mut ends = 0;
        count(vec![folder.path().to_owned()], &cancel, |_, finished| {
            ends += usize::from(finished);
        });
        assert_eq!(ends, 1);
        assert!(start.elapsed() < Duration::from_millis(200));
    }

    #[test]
    fn a_measurement_that_runs_is_stopped_soon() {
        // Items that have to be asked one by one, for much longer than the test takes.
        let root = PathBuf::from("C:\\没有这个文件夹");
        let one = |number: u32| root.join(number.to_string()).join("a");
        let paths: Vec<_> = (0..300_000).map(one).collect();
        let cancel = CancelToken::new();
        let mut stopped = None;
        let mut ends = 0;
        count(paths, &cancel, |sums, finished| {
            ends += usize::from(finished);
            if !finished && sums.unreadable > 0 && stopped.is_none() {
                cancel.cancel();
                stopped = Some(Instant::now());
            }
            assert!(!finished || sums.unreadable < 300_000);
        });
        assert_eq!(ends, 1);
        assert!(stopped.unwrap().elapsed() < Duration::from_millis(200));
    }

    #[test]
    fn many_items_of_a_folder_count_like_the_folder() {
        let folder = Folder::new("measure-many");
        let mut paths: Vec<_> = (0..40)
            .map(|number| folder.file(&format!("资料\\{number}.bin"), &[1; 3000]))
            .collect();
        folder.file("资料\\里面\\a.bin", &[1; 5]);
        let place = paths[0].parent().unwrap().to_owned();
        paths.push(place.join("里面"));
        let other = place.join("40.bin");
        std::fs::hard_link(&paths[0], &other).unwrap();
        paths.push(other);
        let [items, all] = [paths.clone(), vec![place.clone()]].map(measured);
        assert_eq!(
            (items.files, items.folders, items.bytes),
            (42.0, 0.0, 120_005.0)
        );
        assert_eq!(all.folders, 1.0);
        assert_eq!(
            (items.files, items.bytes, items.allocated_bytes),
            (all.files, all.bytes, all.allocated_bytes)
        );
        paths.push(place.join("没有"));
        let gone = measured(paths);
        assert_eq!((gone.files, gone.unreadable), (42.0, 1));
    }

    #[test]
    fn items_inside_others_count_once() {
        let paths = ["D:\\a", "D:\\a\\b", "D:\\ab", "D:\\a"].map(PathBuf::from);
        let cancel = CancelToken::new();
        let kept = outermost(paths.to_vec(), &cancel);
        assert_eq!(kept, ["D:\\a", "D:\\ab"].map(PathBuf::from));
        cancel.cancel();
        assert!(outermost(paths.to_vec(), &cancel).is_empty());
    }

    #[test]
    fn a_file_with_several_names_takes_its_space_once() {
        let folder = Folder::new("measure-links");
        let first = folder.file("a\\1.bin", &[1; 5000]);
        folder.file("b\\4.bin", &[1; 300]);
        let [second, third] = ["a\\2.bin", "b\\3.bin"].map(|name| folder.path().join(name));
        for name in [&second, &third] {
            std::fs::hard_link(&first, name).unwrap();
        }
        let all = measured(vec![folder.path().to_owned()]);
        assert_eq!((all.files, all.bytes), (4.0, 5300.0));
        // Also when the names are asked for one by one, or some of them inside a folder.
        let one = measured(vec![first.clone(), second, third]);
        assert_eq!((one.files, one.bytes), (3.0, 5000.0));
        let mixed = measured(vec![folder.path().join("b"), first]);
        assert_eq!((mixed.files, mixed.bytes), (3.0, 5300.0));
        for sums in [all, one, mixed] {
            assert!(sums.allocated_bytes < 15_000.0, "{sums:?}");
        }
    }

    #[test]
    fn a_file_without_a_number_always_counts() {
        let seen = Seen::default();
        let first = [Some(17), Some(1), Some(17), None, None].map(|number| seen.first(number));
        assert_eq!(first, [true, true, false, true, true]);
    }

    /// What is only online takes no space, whatever its folder says.
    #[test]
    fn special_files_are_asked_for_their_space() {
        let folder = Folder::new("measure-cloud");
        let file = folder.file("a.bin", &[1; 5000]);
        let said = 1 << 40;
        const RECALL_ON_DATA_ACCESS: u32 = 0x0040_0000;
        for (attributes, asked) in [
            (0, false),
            (FILE_ATTRIBUTE_COMPRESSED.0, true),
            (FILE_ATTRIBUTE_SPARSE_FILE.0, true),
            (RECALL_ON_DATA_ACCESS, true),
        ] {
            let entry = Entry {
                size: 5000,
                allocated: Some(said),
                ..Entry::new(attributes, 0)
            };
            assert_eq!(on_disk(&file, &entry) < said, asked, "{attributes:x}");
        }
    }

    #[test]
    fn links_are_counted_and_not_followed() {
        if !windows_only("links to folders") {
            return;
        }
        let folder = Folder::new("measure-junction");
        let far = Folder::new("measure-far");
        far.file("a.bin", &[1; 5000]);
        folder.file("b.bin", &[1; 7]);
        let link = folder.path().join("链接");
        crate::testing::junction(&link, far.path());
        let sums = measured(vec![folder.path().to_owned()]);
        assert_eq!((sums.files, sums.folders, sums.bytes), (1.0, 1.0, 7.0));
        let sums = measured(vec![link]);
        assert_eq!((sums.files, sums.folders, sums.bytes), (0.0, 0.0, 0.0));
    }

    struct Alone(Arc<Measures>);

    impl Module for Alone {
        fn name(&self) -> &'static str {
            "measure"
        }
        fn register(self: Arc<Self>, builder: &mut Builder) {
            self.0.register(builder);
        }
    }

    #[test]
    fn a_measurement_is_stopped_by_its_window_and_number() {
        let measures = Arc::new(Measures::default());
        let running = |window, measure| {
            let cancel = CancelToken::new();
            let entry = (0, cancel.clone());
            measures.lock().insert((WindowId(window), measure), entry);
            cancel
        };
        let all = [(1, 1), (1, 2), (2, 1), (3, 1)].map(|(window, number)| running(window, number));
        let stopped = || all.each_ref().map(CancelToken::is_cancelled);
        let alone = Builder::new().module(Alone(measures.clone()));
        let runtime = alone.build(Arc::new(NoWindow));
        let window = runtime.context().for_window(WindowId(1));
        window
            .call::<StopMeasuring>(StopMeasure { measure: 2 })
            .unwrap();
        assert_eq!(stopped(), [false, true, false, false]);
        measures.window_closed(WindowId(2));
        assert_eq!(stopped(), [false, true, true, false]);
        measures.stop();
        assert_eq!(stopped(), [true; 4]);
    }

    #[test]
    fn stopping_at_once_does_not_wait_for_many_items() {
        let root = PathBuf::from("Z:\\没有\\这个\\文件夹");
        let paths: Vec<_> = (0..300_000)
            .map(|number| root.join(number.to_string()))
            .collect();
        let cancel = CancelToken::new();
        cancel.cancel();
        let start = Instant::now();
        let mut ends = 0;
        count(paths, &cancel, |_, finished| ends += usize::from(finished));
        assert_eq!(ends, 1);
        assert!(start.elapsed() < Duration::from_millis(200));
    }
}
