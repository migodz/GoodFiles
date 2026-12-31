//! Applications that keep a drive in use.
//!
//! Windows cannot say who has files open on a drive; the restart manager only answers for
//! files that are named to it. This asks what can be known without administrator rights: who
//! uses the files that are found on it in a short time, which programs were started from it, and
//! what Windows wrote down when it refused to let the device go.

use crate::items;
use crate::native::{self, Handle};
use gf_contracts::ops::BlockingApp;
use std::collections::{BTreeSet, VecDeque};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};
use windows::Wdk::Storage::FileSystem::{
    FileProcessIdsUsingFileInformation, NtQueryInformationFile,
};
use windows::Win32::Storage::FileSystem::{
    FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT, FILE_READ_ATTRIBUTES,
    GetFileVersionInfoSizeW, GetFileVersionInfoW, VerQueryValueW,
};
use windows::Win32::System::EventLog::{
    EVT_HANDLE, EvtClose, EvtNext, EvtQuery, EvtQueryChannelPath, EvtQueryReverseDirection,
    EvtRender, EvtRenderEventXml,
};
use windows::Win32::System::IO::IO_STATUS_BLOCK;
use windows::Win32::System::ProcessStatus::K32EnumProcesses;
use windows::Win32::System::Threading::{
    OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW,
};
use windows::core::{HSTRING, PWSTR, w};

/// Windows writes its log at least once in a second.
pub const LOGGED: Duration = Duration::from_millis(1500);

/// Enough for some ten thousand files.
const SEARCH: Duration = Duration::from_secs(1);

/// Answers after a drive was refused, and may be empty. `patience` is how long the log of
/// Windows may take when nobody else is found. It only knows about devices that Windows was
/// asked to take out.
pub fn of(letters: &[char], patience: Duration) -> Vec<BlockingApp> {
    let start = Instant::now();
    // Closing Windows itself or this application helps nobody.
    let other = |id: &u32| *id > 4 && *id != std::process::id();
    let mut ids: BTreeSet<_> = processes()
        .into_iter()
        .filter(|&id| {
            let program = program(id);
            let drive = program.and_then(|program| native::drive_letter(&program));
            drive.is_some_and(|drive| letters.contains(&drive))
        })
        .collect();
    let roots = letters.iter().map(|&letter| native::root(letter).into());
    ids.extend(users_inside(roots.collect(), SEARCH));
    ids.retain(other);
    let patience = if ids.is_empty() {
        patience.saturating_sub(start.elapsed())
    } else {
        Duration::ZERO
    };
    ids.extend(find(patience, refusals));
    ids.into_iter()
        .filter(other)
        .filter_map(|id| {
            Some(BlockingApp {
                name: name(&program(id)?),
                process_id: id,
            })
        })
        .collect()
}

/// Looks again until something is there.
fn find(patience: Duration, look: impl Fn() -> Vec<u32>) -> Vec<u32> {
    const PAUSE: Duration = Duration::from_millis(100);
    let start = Instant::now();
    loop {
        let found = look();
        if !found.is_empty() || start.elapsed() >= patience {
            return found;
        }
        std::thread::sleep(PAUSE);
    }
}

/// Processes that have one of the folders open, or anything in them. Folders close to the
/// first ones are searched before those further inside.
fn users_inside(folders: Vec<PathBuf>, limit: Duration) -> BTreeSet<u32> {
    let start = Instant::now();
    let mut ids = BTreeSet::new();
    let mut ask = |path: &Path| {
        let flags = FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT;
        let file = Handle::open(&native::verbatim(path), FILE_READ_ATTRIBUTES.0, flags);
        ids.extend(file.and_then(|file| users(&file)).unwrap_or_default());
    };
    let mut folders = VecDeque::from(folders);
    'search: while let Some(folder) = folders.pop_front() {
        ask(&folder);
        let Ok(entries) = std::fs::read_dir(&folder) else {
            continue;
        };
        for entry in entries.flatten() {
            if start.elapsed() >= limit {
                break 'search;
            }
            // Neither a link nor a junction is a folder here.
            if entry.file_type().is_ok_and(|kind| kind.is_dir()) {
                folders.push_back(entry.path());
            } else {
                ask(&entry.path());
            }
        }
    }
    ids
}

/// The answer is a number of processes, then their identifiers, each as wide as a pointer.
fn users(file: &Handle) -> windows::core::Result<Vec<u32>> {
    let mut answer = [0_usize; 1024];
    let mut status = IO_STATUS_BLOCK::default();
    // SAFETY: the buffers live until the call returns, and the size is that of `answer`.
    unsafe {
        NtQueryInformationFile(
            file.0,
            &mut status,
            answer.as_mut_ptr().cast(),
            size_of_val(&answer) as u32,
            FileProcessIdsUsingFileInformation,
        )
    }
    .ok()?;
    let count = answer[0] as u32 as usize;
    let ids = answer[1..].iter().take(count);
    Ok(ids.map(|&id| id as u32).collect())
}

fn processes() -> Vec<u32> {
    let mut ids = vec![0; 4096];
    let mut bytes = 0;
    // SAFETY: the size is that of the buffer.
    let found = unsafe {
        let size = size_of_val(ids.as_slice()) as u32;
        K32EnumProcesses(ids.as_mut_ptr(), size, &mut bytes)
    };
    ids.truncate(if found.as_bool() {
        bytes as usize / size_of::<u32>()
    } else {
        0
    });
    ids
}

fn program(id: u32) -> Option<PathBuf> {
    let mut path = [0; 1024];
    let mut length = path.len() as u32;
    // SAFETY: `length` is the size of the buffer; the handle is closed once.
    unsafe {
        let process = Handle(OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, id).ok()?);
        let path = PWSTR(path.as_mut_ptr());
        QueryFullProcessImageNameW(process.0, PROCESS_NAME_WIN32, path, &mut length).ok()?;
    }
    Some(native::path(&path))
}

/// As the task manager writes it: what the program says about itself, or else its file name.
fn name(program: &Path) -> String {
    let file = program.file_name().unwrap_or(program.as_os_str());
    description(program).unwrap_or_else(|| file.to_string_lossy().into_owned())
}

fn description(program: &Path) -> Option<String> {
    let file = HSTRING::from(program.as_os_str());
    // SAFETY: the answers point into `about`, which lives until the end; the lengths come from
    // Windows.
    unsafe {
        let size = GetFileVersionInfoSizeW(&file, None);
        let mut about = vec![0_u8; size as usize];
        GetFileVersionInfoW(&file, None, size, about.as_mut_ptr().cast()).ok()?;
        let find = |what: &HSTRING| {
            let (mut found, mut length) = (std::ptr::null_mut(), 0);
            let result = VerQueryValueW(about.as_ptr().cast(), what, &mut found, &mut length);
            let found = found.cast_const().cast::<u16>();
            (result.as_bool() && length > 0).then_some((found, length as usize))
        };
        // Language and code page of the texts.
        let (language, _) = find(&HSTRING::from("\\VarFileInfo\\Translation"))?;
        let (language, page) = (*language, *language.add(1));
        let text = format!("\\StringFileInfo\\{language:04x}{page:04x}\\FileDescription");
        let (text, length) = find(&HSTRING::from(text))?;
        let text = items::text(std::slice::from_raw_parts(text, length));
        let text = text.trim();
        (!text.is_empty()).then(|| text.to_owned())
    }
}

/// Processes that Windows named in its log in the last seconds, when it refused to let a
/// device go.
fn refusals() -> Vec<u32> {
    let query = w!(
        "*[System[Provider[@Name='Microsoft-Windows-Kernel-PnP'] and EventID=225 and \
         TimeCreated[timediff(@SystemTime) <= 5000]]]"
    );
    let flags = EvtQueryChannelPath.0 | EvtQueryReverseDirection.0;
    // SAFETY: the texts live until the call returns.
    let Ok(found) = (unsafe { EvtQuery(None, w!("System"), query, flags) }) else {
        return Vec::new();
    };
    let found = Entry(found);
    let mut ids = Vec::new();
    loop {
        let mut entries = [0_isize; 16];
        let mut count = 0;
        // SAFETY: `count` is set to the number of entries, which are ours to close.
        if unsafe { EvtNext(found.0, &mut entries, 500, 0, &mut count) }.is_err() || count == 0 {
            return ids;
        }
        for entry in &entries[..count as usize] {
            let entry = Entry(EVT_HANDLE(*entry));
            ids.extend(entry.text().as_deref().and_then(process_in));
        }
    }
}

/// A handle to the log of Windows.
struct Entry(EVT_HANDLE);

impl Drop for Entry {
    fn drop(&mut self) {
        // SAFETY: our own handle, closed once.
        let _ = unsafe { EvtClose(self.0) };
    }
}

impl Entry {
    fn text(&self) -> Option<String> {
        let mut text = vec![0_u16; 16 * 1024];
        let (mut used, mut values) = (0, 0);
        // SAFETY: the buffer has the size that is passed.
        unsafe {
            EvtRender(
                None,
                self.0,
                EvtRenderEventXml.0,
                size_of_val(text.as_slice()) as u32,
                Some(text.as_mut_ptr().cast()),
                &mut used,
                &mut values,
            )
        }
        .ok()?;
        Some(items::text(&text))
    }
}

/// From `<Data Name='ProcessId'>1234</Data>`.
fn process_in(entry: &str) -> Option<u32> {
    let (_, rest) = entry.split_once("Name='ProcessId'>")?;
    let (id, _) = rest.split_once('<')?;
    id.trim().parse().ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{Folder, on_wine, windows_only};
    use std::cell::Cell;
    use windows::Win32::Storage::FileSystem::{
        FILE_ACCESS_RIGHTS, FILE_LIST_DIRECTORY, FILE_READ_DATA, FILE_TRAVERSE,
    };

    #[test]
    fn an_entry_that_comes_late_is_found() {
        let looks = Cell::new(0);
        let late = || {
            looks.set(looks.get() + 1);
            if looks.get() == 3 {
                vec![7]
            } else {
                Vec::new()
            }
        };
        assert_eq!(find(Duration::from_secs(10), late), [7]);
        assert_eq!(looks.get(), 3);
        // Nobody waits without a reason, or for ever.
        looks.set(10);
        assert!(find(Duration::ZERO, late).is_empty());
        assert_eq!(looks.get(), 11);
        let start = Instant::now();
        assert!(find(Duration::from_millis(150), Vec::new).is_empty());
        assert!(start.elapsed() >= Duration::from_millis(150));
    }

    #[test]
    fn the_log_of_windows_names_the_process() {
        let entry = "<Event xmlns='http://schemas.microsoft.com/win/2004/08/events/event'>\
             <System><EventID>225</EventID><Execution ProcessID='4' ThreadID='8'/></System>\
             <EventData><Data Name='ProcessNameLength'>58</Data>\
             <Data Name='ProcessName'>\\Device\\HarddiskVolume3\\Windows\\System32\\cmd.exe</Data>\
             <Data Name='ProcessId'>6412</Data><Data Name='DeviceInstanceLength'>3</Data>\
             <Data Name='DeviceInstance'>USB</Data></EventData></Event>";
        assert_eq!(process_in(entry), Some(6412));
        assert_eq!(process_in("<Event/>"), None);
    }

    #[test]
    fn programs_have_names() {
        let own = program(std::process::id()).unwrap();
        assert_eq!(own, std::env::current_exe().unwrap());
        // The test program says nothing about itself.
        assert_eq!(name(&own), own.file_name().unwrap().to_string_lossy());
        assert!(processes().contains(&std::process::id()));
        if !on_wine() {
            let system = std::env::var_os("windir").unwrap();
            let shell = Path::new(&system).join("System32\\cmd.exe");
            assert_ne!(name(&shell), "cmd.exe");
        }
    }

    #[test]
    fn a_program_with_a_file_somewhere_inside_is_found() {
        if !windows_only("another application that uses a file") {
            return;
        }
        let folder = Folder::new("inside");
        let inner = folder.path().join("a").join("b");
        std::fs::create_dir_all(&inner).unwrap();
        folder.file("free.txt", b"x");
        let search = |limit| users_inside(vec![folder.path().to_owned()], limit);
        let long = Duration::from_secs(30);
        // It waits for a key, and what it says goes to the file.
        let mut user = std::process::Command::new("cmd.exe")
            .args(["/d", "/c", "pause"])
            .stdin(std::process::Stdio::piped())
            .stdout(std::fs::File::create(inner.join("used.txt")).unwrap())
            .spawn()
            .unwrap();
        let (found, hurried) = (search(long), search(Duration::ZERO));
        drop(user.stdin.take());
        user.wait().unwrap();
        assert!(found.contains(&user.id()), "{found:?}");
        assert!(!hurried.contains(&user.id()));
        assert!(!search(long).contains(&user.id()));
    }

    #[test]
    fn users_of_a_folder_are_found() {
        if !windows_only("applications that use a file") {
            return;
        }
        let folder = Folder::new("users");
        let file = folder.file("used.txt", b"x");
        let found = |path: &Path, access: FILE_ACCESS_RIGHTS| {
            let name = HSTRING::from(path.as_os_str());
            let open = |access: FILE_ACCESS_RIGHTS| {
                Handle::open(&name, access.0, FILE_FLAG_BACKUP_SEMANTICS).unwrap()
            };
            let _user = open(access);
            users(&open(FILE_READ_ATTRIBUTES))
                .map(|ids| ids.contains(&std::process::id()))
                .map_err(|cause| cause.code())
        };
        let all = [
            found(folder.path(), FILE_LIST_DIRECTORY),
            found(folder.path(), FILE_TRAVERSE),
            found(&file, FILE_READ_DATA),
        ];
        // The one that only asks does not count, and the working folder of a program does.
        assert_eq!(all, [Ok(true); 3]);
        // Whatever the log has, it is read without an error.
        drop(refusals());
    }
}
