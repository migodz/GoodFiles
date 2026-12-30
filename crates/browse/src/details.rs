//! What rows from different folders show.
//!
//! Every drive and share is asked by threads of its own, so one that does not answer costs only
//! its own items.

use crate::reach::{self, Queue};
use crate::resolve::{given, on_disk};
use gf_contracts::browse::{ItemDetails, ItemDetailsList, ItemState};
use gf_contracts::{ErrorCode, ErrorInfo, FileKind, TimestampMs, path_from_text};
use gf_runtime::{Context, Result};
use std::collections::HashMap;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::channel;
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

/// Items that have not answered by then are shown as offline.
const PATIENCE: Duration = Duration::from_secs(2);

/// Threads of one request at one place, fewer than may be there at all: a long list leaves room
/// for a short one.
const THREADS: usize = 4;

#[derive(Default)]
pub struct Details {
    queue: Queue,
}

/// Without opening the item, so files in the cloud stay there.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Attributes {
    folder: bool,
    /// Nothing for a link to a file, which has no size of its own.
    size: Option<u64>,
    modified_ms: Option<TimestampMs>,
}

/// The items of a request on one drive or share.
struct Group {
    /// Positions in the request.
    items: Vec<(usize, PathBuf)>,
    next: AtomicUsize,
    /// Whether the drive or the share itself is there. Asked when the first item is not.
    connected: OnceLock<bool>,
}

impl Details {
    pub fn get(&self, context: &Context, paths: Vec<String>) -> Result<ItemDetailsList> {
        self.within(context, paths, PATIENCE, attributes)
    }

    fn within(
        &self,
        context: &Context,
        paths: Vec<String>,
        patience: Duration,
        attributes: fn(&Path) -> io::Result<Attributes>,
    ) -> Result<ItemDetailsList> {
        let deadline = Instant::now() + patience;
        let mut items: Vec<ItemDetails> = paths.into_iter().map(unknown).collect();
        let mut groups: HashMap<String, Vec<(usize, PathBuf)>> = HashMap::new();
        for (at, item) in items.iter().enumerate() {
            let path = given(&path_from_text(&item.path))?;
            let group = groups.entry(reach::place(&item.path));
            group.or_default().push((at, path));
        }
        let (send, answers) = channel();
        for (place, items) in groups {
            let threads = items.len().min(THREADS);
            let group = Arc::new(Group {
                items,
                next: AtomicUsize::new(0),
                connected: OnceLock::new(),
            });
            for _ in 0..threads {
                let (group, place, send) = (group.clone(), place.clone(), send.clone());
                let queue = self.queue.clone();
                reach::start("details", move || {
                    let Some(_turn) = queue.turn(&place, deadline) else {
                        return;
                    };
                    while Instant::now() < deadline
                        && let Some((at, path)) = group.next()
                    {
                        // Nobody waits any more when this fails.
                        if send.send((*at, group.look_at(path, attributes))).is_err() {
                            return;
                        }
                    }
                });
            }
        }
        drop(send);
        while let Some((at, (state, found))) = reach::answer(context, &answers, deadline)? {
            let item = &mut items[at];
            item.state = state;
            if let Some(found) = found {
                if found.folder {
                    item.kind = FileKind::Folder;
                }
                item.size = found.size.map(|size| size as f64);
                item.modified_ms = found.modified_ms;
            }
        }
        Ok(ItemDetailsList { items })
    }
}

impl Group {
    fn next(&self) -> Option<&(usize, PathBuf)> {
        self.items.get(self.next.fetch_add(1, Ordering::Relaxed))
    }

    fn look_at(
        &self,
        path: &Path,
        attributes: fn(&Path) -> io::Result<Attributes>,
    ) -> (ItemState, Option<Attributes>) {
        let error = match attributes(path) {
            Ok(found) => return (ItemState::Present, Some(found)),
            Err(error) => ErrorInfo::from_io(&error).code,
        };
        let state = match error {
            // It is there, and nothing else is known.
            ErrorCode::AccessDenied | ErrorCode::InUse => ItemState::Present,
            // A folder on the way is gone too, or a file is in its place.
            ErrorCode::NotFound
            | ErrorCode::NotAFolder
            | ErrorCode::InvalidName
            | ErrorCode::PathTooLong
                if self.connected(path, attributes) =>
            {
                ItemState::Missing
            }
            _ => ItemState::Offline,
        };
        (state, None)
    }

    fn connected(&self, path: &Path, attributes: fn(&Path) -> io::Result<Attributes>) -> bool {
        *self.connected.get_or_init(|| {
            let root = path.ancestors().last().unwrap_or(path);
            match attributes(root) {
                Ok(_) => true,
                Err(error) => ErrorInfo::from_io(&error).code == ErrorCode::AccessDenied,
            }
        })
    }
}

/// What is known without an answer.
fn unknown(path: String) -> ItemDetails {
    let extension = Path::new(&path).extension().and_then(|e| e.to_str());
    ItemDetails {
        kind: extension.map_or(FileKind::Other, FileKind::of_extension),
        path,
        state: ItemState::Offline,
        size: None,
        modified_ms: None,
    }
}

/// One call, which opens nothing.
#[cfg(windows)]
fn attributes(path: &Path) -> io::Result<Attributes> {
    use windows::Win32::Storage::FileSystem::{
        FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_REPARSE_POINT, GetFileAttributesExW,
        GetFileExInfoStandard, WIN32_FILE_ATTRIBUTE_DATA,
    };
    use windows::core::HSTRING;
    let path = on_disk(path);
    let mut found = WIN32_FILE_ATTRIBUTE_DATA::default();
    // SAFETY: `found` is what this level asks for and outlives the call, as does the path.
    unsafe {
        GetFileAttributesExW(
            &HSTRING::from(path.as_os_str()),
            GetFileExInfoStandard,
            (&raw mut found).cast(),
        )?;
    }
    let has = |attribute: u32| found.dwFileAttributes & attribute != 0;
    let folder = has(FILE_ATTRIBUTE_DIRECTORY.0);
    // Files in the cloud are reparse points as well; only a second question tells.
    let link = !folder
        && has(FILE_ATTRIBUTE_REPARSE_POINT.0)
        && std::fs::symlink_metadata(&path).is_ok_and(|file| file.is_symlink());
    let size = u64::from(found.nFileSizeHigh) << 32 | u64::from(found.nFileSizeLow);
    let time = found.ftLastWriteTime;
    let time = u64::from(time.dwHighDateTime) << 32 | u64::from(time.dwLowDateTime);
    Ok(Attributes {
        folder,
        size: (!folder && !link).then_some(size),
        modified_ms: milliseconds(time),
    })
}

/// Windows counts 100 ns from the year 1601. File systems that know no time write 0.
#[cfg(any(windows, test))]
fn milliseconds(time: u64) -> Option<TimestampMs> {
    const TO_1970_MS: i64 = 11_644_473_600_000;
    (time != 0).then_some((time / 10_000).cast_signed() - TO_1970_MS)
}

#[cfg(not(windows))]
fn attributes(path: &Path) -> io::Result<Attributes> {
    let link = std::fs::symlink_metadata(on_disk(path))?;
    let folder = link.is_dir() || link.is_symlink() && path.is_dir();
    let modified = link.modified()?.duration_since(std::time::UNIX_EPOCH);
    Ok(Attributes {
        folder,
        size: link.is_file().then_some(link.len()),
        modified_ms: modified.ok().map(|time| time.as_millis() as TimestampMs),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tests::Frames;
    use gf_contracts::path_text;
    use gf_runtime::{Builder, Runtime, WindowId};
    use std::fs;

    fn runtime() -> Runtime {
        Builder::new().build(Arc::new(Frames::default()))
    }

    fn text(path: impl AsRef<Path>) -> String {
        path_text(path)
    }

    #[test]
    fn every_item_is_described_in_the_order_of_the_request() {
        let folder = std::env::temp_dir().join(format!("gf-details-{}", std::process::id()));
        fs::create_dir_all(folder.join("folder.png")).unwrap();
        fs::write(folder.join("样片.mp4"), "12345").unwrap();
        fs::write(folder.join("empty"), "").unwrap();
        let link = folder.join("link");
        #[cfg(windows)]
        crate::win::files::junction(&link, &folder.join("folder.png")).unwrap();
        #[cfg(unix)]
        std::os::unix::fs::symlink(folder.join("folder.png"), &link).unwrap();
        let names = [
            "样片.mp4",
            "gone.pdf",
            "folder.png",
            "gone/a.jpg",
            "link",
            "样片.mp4/a",
            "empty",
            "样片.mp4",
        ];
        let paths: Vec<String> = names.map(|name| text(folder.join(name))).to_vec();
        let list = Details::default().get(runtime().context(), paths.clone());
        let items = list.unwrap().items;
        let shown: Vec<_> = items
            .iter()
            .map(|item| (item.state, item.kind, item.size))
            .collect();
        let video = (ItemState::Present, FileKind::Video, Some(5.0));
        let folders = (ItemState::Present, FileKind::Folder, None);
        let missing = |kind| (ItemState::Missing, kind, None);
        let expected = [
            video,
            missing(FileKind::Pdf),
            folders,
            missing(FileKind::Image),
            folders,
            missing(FileKind::Other),
            (ItemState::Present, FileKind::Other, Some(0.0)),
            video,
        ];
        assert_eq!(shown, expected);
        let same: Vec<String> = items.iter().map(|item| item.path.clone()).collect();
        assert_eq!(same, paths);
        let modified = fs::metadata(&paths[0]).unwrap().modified().unwrap();
        let modified = modified.duration_since(std::time::UNIX_EPOCH).unwrap();
        assert_eq!(items[0].modified_ms, Some(modified.as_millis() as i64));
        assert_eq!(items[1].modified_ms, None);
        #[cfg(windows)]
        fs::remove_dir(&link).unwrap();
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn times_are_counted_from_1970() {
        assert_eq!(milliseconds(0), None);
        assert_eq!(milliseconds(116_444_736_000_000_000), Some(0));
        assert_eq!(
            milliseconds(133_801_632_000_010_000),
            Some(1_735_689_600_001)
        );
        assert_eq!(milliseconds(10_000), Some(1 - 11_644_473_600_000));
    }

    /// A place that says what the names ask for; the share `off` is not there.
    fn sample(path: &Path) -> io::Result<Attributes> {
        let path = text(path).replace('\\', "/");
        let name = path.rsplit('/').next().unwrap_or("");
        let off = path.contains("off");
        match name {
            "stuck" => {
                std::thread::sleep(Duration::from_secs(5));
                Err(io::ErrorKind::NotFound.into())
            }
            "denied" => Err(io::ErrorKind::PermissionDenied.into()),
            "gone" => Err(io::ErrorKind::NotFound.into()),
            "network" => Err(io::ErrorKind::NetworkDown.into()),
            "broken" => Err(io::Error::other("something else")),
            _ if off => Err(io::ErrorKind::NotFound.into()),
            _ => Ok(Attributes {
                folder: false,
                size: Some(1),
                modified_ms: Some(2),
            }),
        }
    }

    fn states(paths: &[&str], patience: Duration) -> Vec<ItemState> {
        let paths = paths.iter().map(|path| (*path).to_owned()).collect();
        let list = Details::default().within(runtime().context(), paths, patience, sample);
        let items = list.unwrap().items;
        for item in &items {
            assert!(item.state == ItemState::Present || item.size.is_none());
        }
        items.into_iter().map(|item| item.state).collect()
    }

    #[test]
    fn what_is_gone_is_told_apart_from_what_is_not_connected() {
        use ItemState::{Missing, Offline, Present};
        let paths = ["denied", "gone", "network", "broken", "a"].map(|n| format!("//nas/on/{n}"));
        let paths: Vec<&str> = paths.iter().map(String::as_str).collect();
        let long = Duration::from_secs(10);
        let expected = [Present, Missing, Offline, Offline, Present];
        assert_eq!(states(&paths, long), expected);
        // The answer about one is not taken for the other.
        #[cfg(windows)]
        assert_eq!(
            states(&["//nas/off/gone", "//nas/on/gone"], long),
            [Offline, Missing]
        );
        let denied = Details::default().within(
            runtime().context(),
            vec!["//nas/on/denied".into()],
            long,
            sample,
        );
        let denied = &denied.unwrap().items[0];
        assert_eq!((denied.size, denied.modified_ms), (None, None));
    }

    #[test]
    fn a_place_that_does_not_answer_costs_only_its_own_items() {
        use ItemState::{Offline, Present};
        let start = Instant::now();
        // More than there are threads, and none of them reaches `a`.
        let stuck = ["//nas/slow/stuck"; THREADS + 1];
        let paths = [
            &["C:/a", "//nas/on/a"],
            &stuck[..],
            &["//nas/slow/a", "C:/b"],
        ]
        .concat();
        #[cfg(unix)]
        let paths: Vec<&str> = paths
            .iter()
            .map(|path| path.trim_start_matches("C:"))
            .collect();
        let found = states(&paths, Duration::from_millis(500));
        assert!(
            start.elapsed() < Duration::from_secs(3),
            "{:?}",
            start.elapsed()
        );
        let expected = [&[Present; 2], &[Offline; THREADS + 2][..], &[Present]].concat();
        assert_eq!(found, expected);
    }

    #[test]
    fn a_window_that_closes_gets_no_answer() {
        let runtime = runtime();
        let window = runtime.context().for_window(WindowId(2));
        std::thread::scope(|scope| {
            let asked = scope.spawn(|| {
                let paths = vec!["//nas/slow/stuck".to_owned()];
                Details::default().within(&window, paths, Duration::from_secs(60), sample)
            });
            std::thread::sleep(Duration::from_millis(100));
            let start = Instant::now();
            runtime.window_closed(WindowId(2));
            let error = asked.join().unwrap().unwrap_err();
            assert_eq!(error.code, ErrorCode::Cancelled);
            assert!(start.elapsed() < Duration::from_secs(2));
        });
    }

    #[cfg(windows)]
    #[test]
    fn a_letter_without_a_drive_is_offline() {
        // SAFETY: no arguments.
        let present = unsafe { windows::Win32::Storage::FileSystem::GetLogicalDrives() };
        let free = (0..26_u8).rfind(|bit| present & (1 << bit) == 0).unwrap();
        let system = std::env::var("SystemDrive").unwrap();
        let paths = vec![
            format!("{}:\\a.txt", char::from(b'A' + free)),
            format!("{system}\\gf-none.txt"),
            // Nobody may look into this one, but its folder names it.
            format!("{system}\\System Volume Information"),
        ];
        let items = Details::default().get(runtime().context(), paths);
        let states: Vec<_> = items.unwrap().items.iter().map(|item| item.state).collect();
        use ItemState::{Missing, Offline, Present};
        assert_eq!(states, [Offline, Missing, Present]);
    }

    #[test]
    fn a_long_list_is_answered_in_time() {
        let folder = std::env::temp_dir().join(format!("gf-many-{}", std::process::id()));
        fs::create_dir_all(&folder).unwrap();
        let files: Vec<PathBuf> = (0..500).map(|i| folder.join(format!("{i}.txt"))).collect();
        for file in &files {
            fs::write(file, "1").unwrap();
        }
        let paths = files.iter().cycle().take(10_000).map(text).collect();
        let start = Instant::now();
        let items = Details::default()
            .get(runtime().context(), paths)
            .unwrap()
            .items;
        println!("10,000 items in {:?}", start.elapsed());
        assert_eq!(items.len(), 10_000);
        assert!(items.iter().all(|item| item.size == Some(1.0)));
        fs::remove_dir_all(folder).unwrap();
    }
}
