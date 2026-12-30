//! Which applications have a file open, as Windows Update and installers find out.

use gf_contracts::ops::BlockingApp;
use std::collections::VecDeque;
use std::fs::ReadDir;
use std::path::PathBuf;

/// Chosen files, and items inside the chosen folders, that are looked at. More would take
/// noticeable time, and a folder that is in use usually shows with the first files.
const LIMIT: usize = 1000;

/// Empty when Windows cannot tell, for example for files that another computer has open.
pub fn find(paths: &[PathBuf]) -> Vec<BlockingApp> {
    let files = collect(paths);
    let apps = if files.is_empty() {
        vec![]
    } else {
        ask(&files)
    };
    others(apps, std::process::id())
}

/// Each application once, without this one, by name.
fn others(mut apps: Vec<BlockingApp>, own: u32) -> Vec<BlockingApp> {
    apps.retain(|app| app.process_id != own);
    apps.sort_by_key(|app| app.process_id);
    apps.dedup_by_key(|app| app.process_id);
    apps.sort_by(|a, b| (&a.name, a.process_id).cmp(&(&b.name, b.process_id)));
    apps
}

/// Windows answers for files only. The chosen ones come first, then those in the folders, by
/// turns, so that a large folder leaves something for the others. Does not follow links: what
/// they lead to is not part of the folder.
fn collect(paths: &[PathBuf]) -> Vec<PathBuf> {
    let mut files = vec![];
    let mut folders = VecDeque::new();
    for path in paths.iter().take(LIMIT) {
        match std::fs::symlink_metadata(path) {
            Ok(facts) if facts.is_dir() => folders.push_back(Folder::Closed(path.clone())),
            Ok(facts) if facts.is_file() => files.push(path.clone()),
            _ => {}
        }
    }
    let mut steps = 0;
    while let Some(folder) = folders.pop_front()
        && steps < LIMIT
    {
        steps += 1;
        let mut inside = match folder {
            Folder::Closed(path) => match std::fs::read_dir(path) {
                Ok(inside) => Box::new(inside),
                Err(_) => continue,
            },
            Folder::Open(inside) => inside,
        };
        let Some(entry) = inside.next() else {
            continue;
        };
        if let Ok(entry) = entry
            && let Ok(kind) = entry.file_type()
        {
            if kind.is_dir() {
                folders.push_back(Folder::Closed(entry.path()));
            } else if kind.is_file() {
                files.push(entry.path());
            }
        }
        folders.push_back(Folder::Open(inside));
    }
    files
}

enum Folder {
    Closed(PathBuf),
    Open(Box<ReadDir>),
}

#[cfg(not(windows))]
fn ask(_files: &[PathBuf]) -> Vec<BlockingApp> {
    vec![]
}

#[cfg(windows)]
fn ask(files: &[PathBuf]) -> Vec<BlockingApp> {
    use crate::com::wide;
    use windows::Win32::Foundation::{ERROR_MORE_DATA, NO_ERROR};
    use windows::Win32::System::RestartManager::{
        CCH_RM_SESSION_KEY, RM_PROCESS_INFO, RmEndSession, RmGetList, RmRegisterResources,
        RmStartSession,
    };
    use windows::core::{PCWSTR, PWSTR};

    struct Session(u32);
    impl Drop for Session {
        fn drop(&mut self) {
            // SAFETY: The session was started and is ended once.
            let _ = unsafe { RmEndSession(self.0) };
        }
    }

    let mut handle = 0;
    let mut key = [0; CCH_RM_SESSION_KEY as usize + 1];
    // SAFETY: `key` has the length that Windows documents.
    let started = unsafe { RmStartSession(&mut handle, None, PWSTR(key.as_mut_ptr())) };
    if started != NO_ERROR {
        return vec![];
    }
    let session = Session(handle);
    let names: Vec<Vec<u16>> = files
        .iter()
        .map(|file| wide(&crate::paths::shown(file)))
        .collect();
    let names: Vec<PCWSTR> = names.iter().map(|name| PCWSTR(name.as_ptr())).collect();
    // SAFETY: The names end with a zero and outlive the call.
    if unsafe { RmRegisterResources(session.0, Some(&names), None, None) } != NO_ERROR {
        return vec![];
    }
    let mut apps: Vec<RM_PROCESS_INFO> = vec![];
    // Applications can start between two calls; do not chase them for ever.
    for _ in 0..5 {
        let (mut needed, mut count, mut reasons) = (0, apps.len() as u32, 0);
        let buffer = (count > 0).then_some(apps.as_mut_ptr());
        // SAFETY: `count` is the length of the buffer.
        let result = unsafe { RmGetList(session.0, &mut needed, &mut count, buffer, &mut reasons) };
        if result == NO_ERROR {
            apps.truncate(count as usize);
            return apps.iter().map(app).collect();
        }
        if result != ERROR_MORE_DATA {
            break;
        }
        apps = vec![RM_PROCESS_INFO::default(); needed as usize + 4];
    }
    vec![]
}

#[cfg(windows)]
fn app(info: &windows::Win32::System::RestartManager::RM_PROCESS_INFO) -> BlockingApp {
    let name = &info.strAppName;
    let end = name.iter().position(|unit| *unit == 0);
    BlockingApp {
        name: String::from_utf16_lossy(&name[..end.unwrap_or(name.len())]),
        process_id: info.Process.dwProcessId,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_chosen_item_gets_its_turn_up_to_the_limit() {
        let folder = std::env::temp_dir().join(format!("gf-ops-blockers-{}", std::process::id()));
        std::fs::create_dir_all(folder.join("small/b")).unwrap();
        std::fs::create_dir_all(folder.join("large")).unwrap();
        for number in 0..LIMIT + 10 {
            std::fs::write(folder.join(format!("large/{number}")), "").unwrap();
        }
        for name in ["chosen", "small/2", "small/b/3"] {
            std::fs::write(folder.join(name), "").unwrap();
        }
        let at = |name: &str| {
            name.split('/')
                .fold(folder.clone(), |path, part| path.join(part))
        };
        let files = collect(&[at("large"), at("small"), at("chosen"), at("gone")]);
        assert_eq!(files[0], at("chosen"));
        assert!(files.contains(&at("small/2")) && files.contains(&at("small/b/3")));
        assert!(files.len() <= LIMIT && files.len() > LIMIT - 20);
        // Folders count, too.
        for number in 0..LIMIT + 10 {
            std::fs::create_dir(folder.join(format!("small/b/{number}-folder"))).unwrap();
        }
        assert!(collect(&[at("small")]).len() <= 2);
        assert!(find(&[at("gone")]).is_empty());
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn each_application_is_named_once() {
        let app = |name: &str, process_id| BlockingApp {
            name: name.to_owned(),
            process_id,
        };
        // Windows can know a process by several names.
        let apps = vec![
            app("Word", 5),
            app("Editor", 7),
            app("Word.exe", 5),
            app("Own", 1),
        ];
        let mut found = vec![];
        for app in others(apps, 1) {
            found.push((app.name, app.process_id));
        }
        assert_eq!(found, [("Editor".to_owned(), 7), ("Word".to_owned(), 5)]);
    }

    #[cfg(windows)]
    #[test]
    fn the_application_that_has_a_file_open_is_named() {
        use std::process::{Command, Stdio};
        let folder = std::env::temp_dir().join(format!("gf-ops-in-use-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let file = folder.join("报告.txt");
        std::fs::write(&file, "").unwrap();
        // Our own use of the file does not count.
        let own = std::fs::File::open(&file).unwrap();
        assert!(find(std::slice::from_ref(&file)).is_empty());
        // `cmd` keeps the output file open until its input ends.
        let mut other = Command::new("cmd")
            .args(["/d", "/c", "set /p gf= > 报告.txt"])
            .current_dir(&folder)
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .spawn()
            .unwrap();
        let mut found = vec![];
        for _ in 0..100 {
            found = find(std::slice::from_ref(&folder));
            if !found.is_empty() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        drop(other.stdin.take());
        let _ = other.wait();
        drop(own);
        std::fs::remove_dir_all(folder).unwrap();
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].process_id, other.id());
        assert!(!found[0].name.is_empty());
    }
}
