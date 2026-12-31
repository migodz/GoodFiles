//! Earlier states of an item that Windows has kept: shadow copies and the file history.
//!
//! Shadow copies are asked for through the network protocol, which works without administrator
//! rights for shared folders. For local drives it goes through the administrative share of this
//! computer; where the person may not use that, or the server service is off, only the file
//! history is found.

use crate::asked::Asked;
use crate::facts::time;
use crate::native::{self, Handle, verbatim};
use gf_contracts::shell::{GetVersions, Version, Versions};
use gf_contracts::{ErrorCode, TimestampMs, path_text};
use gf_runtime::{Builder, CancelToken, Result};
use std::collections::HashSet;
use std::ffi::OsString;
use std::fs::Metadata;
use std::os::windows::fs::MetadataExt;
use std::path::{Component, Path, PathBuf, Prefix};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::time::{Duration, Instant};
use windows::Win32::Foundation::MAX_PATH;
use windows::Win32::NetworkManagement::WNet::WNetGetConnectionW;
use windows::Win32::Storage::FileSystem::{FILE_FLAG_BACKUP_SEMANTICS, FILE_LIST_DIRECTORY};
use windows::Win32::System::IO::DeviceIoControl;
use windows::core::{HSTRING, PWSTR};

/// A backup drive that is not there keeps the other versions from being shown for this long.
const PATIENCE: Duration = Duration::from_secs(10);

pub fn register(builder: &mut Builder, asked: &Asked) {
    let asked = asked.clone();
    builder.command::<GetVersions>(move |context, params| {
        let path = context.path_of(&params.item)?;
        asked.answer::<GetVersions>(context, None, |stop| versions(path, stop))
    });
}

type Source = fn(&Path) -> Vec<Version>;

fn versions(path: PathBuf, stop: &CancelToken) -> Result<Versions> {
    if path.file_name().is_none() && native::whole_drive(&path).is_none() {
        return Err(ErrorCode::InvalidRequest.into());
    }
    let all = collect(&path, [shadow_copies, file_history], PATIENCE, stop)?;
    let now = std::fs::symlink_metadata(&path).ok();
    let now = now.map(|now| (time(now.last_write_time()).unwrap_or_default(), size(&now)));
    Ok(Versions {
        versions: distinct(all, now),
    })
}

/// What the sources find in this time. One that takes longer ends by itself.
fn collect(
    path: &Path,
    sources: [Source; 2],
    patience: Duration,
    stop: &CancelToken,
) -> Result<Vec<Version>> {
    /// How soon a stop is noticed.
    const NOTICE: Duration = Duration::from_millis(50);
    let (send, found) = mpsc::channel();
    for source in sources {
        let (send, path) = (send.clone(), path.to_owned());
        std::thread::spawn(move || send.send(source(&path)));
    }
    drop(send);
    let start = Instant::now();
    let mut all = Vec::new();
    while start.elapsed() < patience {
        stop.check()?;
        match found.recv_timeout(NOTICE) {
            Ok(part) => all.extend(part),
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => break,
        }
    }
    Ok(all)
}

/// Newest first. For a folder nothing says whether its contents are the same, so all stay.
fn distinct(mut all: Vec<Version>, now: Option<(TimestampMs, Option<f64>)>) -> Vec<Version> {
    all.sort_by_key(|version| std::cmp::Reverse(version.taken_ms));
    let key = |modified: TimestampMs, size: f64| (modified, size.to_bits());
    let mut seen: HashSet<_> = now
        .and_then(|(modified, size)| Some(key(modified, size?)))
        .into_iter()
        .collect();
    all.retain(|version| match version.size {
        Some(size) => seen.insert(key(version.modified_ms, size)),
        None => true,
    });
    all
}

fn size(metadata: &Metadata) -> Option<f64> {
    (!metadata.is_dir()).then(|| metadata.file_size() as f64)
}

fn version(path: PathBuf, name: String, taken_ms: TimestampMs) -> Option<Version> {
    let metadata = std::fs::symlink_metadata(&path).ok()?;
    Some(Version {
        path: path_text(&path),
        name,
        taken_ms,
        modified_ms: time(metadata.last_write_time()).unwrap_or(taken_ms),
        size: size(&metadata),
    })
}

fn name_of(path: &Path) -> String {
    path_text(path.file_name().unwrap_or(path.as_os_str()))
}

fn shadow_copies(path: &Path) -> Vec<Version> {
    let Some((share, inside)) = shared_place(path, &connection) else {
        return Vec::new();
    };
    let folder = share.join(inside.parent().unwrap_or(Path::new("")));
    let tokens = snapshots(&folder).or_else(|| snapshots(&share));
    tokens
        .unwrap_or_default()
        .into_iter()
        .filter_map(|token| {
            let taken = snapshot_time(&token)?;
            version(share.join(&token).join(&inside), name_of(path), taken)
        })
        .collect()
}

/// The shared folder an item is reached through, and its place in there.
fn shared_place(
    path: &Path,
    connection: &dyn Fn(char) -> Option<PathBuf>,
) -> Option<(PathBuf, PathBuf)> {
    let mut components = path.components();
    let Some(Component::Prefix(prefix)) = components.next() else {
        return None;
    };
    components.next();
    let inside = components.as_path().to_owned();
    let share = match prefix.kind() {
        Prefix::Disk(letter) | Prefix::VerbatimDisk(letter) => {
            let letter = char::from(letter);
            match connection(letter) {
                // The drive may stand for a folder inside a share.
                Some(place) => return shared_place(&place.join(inside), &|_| None),
                None => PathBuf::from(format!(r"\\localhost\{letter}$\")),
            }
        }
        Prefix::UNC(server, share) | Prefix::VerbatimUNC(server, share) => {
            let mut text = OsString::from(r"\\");
            text.push(server);
            text.push("\\");
            text.push(share);
            text.push("\\");
            text.into()
        }
        _ => return None,
    };
    Some((share, inside))
}

/// Where a network drive leads.
fn connection(letter: char) -> Option<PathBuf> {
    let mut place = [0; MAX_PATH as usize + 1];
    let mut size = place.len() as u32;
    // SAFETY: the texts and `size` live until the call returns; the size is that of `place`.
    unsafe {
        WNetGetConnectionW(
            &HSTRING::from(format!("{letter}:")),
            Some(PWSTR(place.as_mut_ptr())),
            &mut size,
        )
    }
    .ok()
    .ok()?;
    Some(native::path(&place))
}

/// Names of the snapshots that hold a folder.
fn snapshots(folder: &Path) -> Option<Vec<String>> {
    const FSCTL_SRV_ENUMERATE_SNAPSHOTS: u32 = 0x0014_4064;
    /// Room for more than the 512 snapshots that a volume can have.
    const SIZE: usize = 64 * 1024;
    let handle = Handle::open(
        &verbatim(folder),
        FILE_LIST_DIRECTORY.0,
        FILE_FLAG_BACKUP_SEMANTICS,
    )
    .ok()?;
    let mut answer = vec![0_u32; SIZE / 4];
    let mut length = 0;
    // SAFETY: the buffer and `length` live until the call returns; the size is that of it.
    unsafe {
        DeviceIoControl(
            handle.0,
            FSCTL_SRV_ENUMERATE_SNAPSHOTS,
            None,
            0,
            Some(answer.as_mut_ptr().cast()),
            SIZE as u32,
            Some(&mut length),
            None,
        )
    }
    .ok()?;
    let bytes: Vec<u8> = answer.iter().flat_map(|part| part.to_le_bytes()).collect();
    Some(tokens(bytes.get(..length as usize)?))
}

/// Three numbers of 4 bytes, then the names, each with a zero at its end.
fn tokens(answer: &[u8]) -> Vec<String> {
    let names = answer.get(12..).unwrap_or_default();
    let units: Vec<u16> = names
        .as_chunks::<2>()
        .0
        .iter()
        .map(|unit| u16::from_le_bytes(*unit))
        .collect();
    units
        .split(|&unit| unit == 0)
        .filter(|name| !name.is_empty())
        .map(String::from_utf16_lossy)
        .collect()
}

/// `@GMT-2026.12.30-11.22.33`
fn snapshot_time(token: &str) -> Option<TimestampMs> {
    let (date, clock) = token.strip_prefix("@GMT-")?.split_once('-')?;
    utc(&numbers(date, '.')?, &numbers(clock, '.')?)
}

fn file_history(path: &Path) -> Vec<Version> {
    let Some(local) = std::env::var_os("LOCALAPPDATA") else {
        return Vec::new();
    };
    let folder = Path::new(&local).join(r"Microsoft\Windows\FileHistory\Configuration");
    // The second file is a copy for the case that the first one is damaged.
    let store = ["Config1.xml", "Config2.xml"]
        .iter()
        .find_map(|file| store(&decoded(&std::fs::read(folder.join(file)).ok()?)));
    store.map_or_else(Vec::new, |store| kept_in(&store, path))
}

fn decoded(bytes: &[u8]) -> String {
    match bytes {
        [0xFF, 0xFE, rest @ ..] => {
            let units = rest.as_chunks::<2>().0.iter();
            char::decode_utf16(units.map(|unit| u16::from_le_bytes(*unit)))
                .map(|unit| unit.unwrap_or(char::REPLACEMENT_CHARACTER))
                .collect()
        }
        _ => String::from_utf8_lossy(bytes).into_owned(),
    }
}

/// Folder in which the file history keeps its copies, from its configuration.
fn store(configuration: &str) -> Option<PathBuf> {
    let value = |name: &str| {
        let after = configuration.split_once(&format!("<{name}>"))?.1;
        let text = after.split_once(&format!("</{name}>"))?.0.trim();
        let text = text
            .replace("&lt;", "<")
            .replace("&gt;", ">")
            .replace("&quot;", "\"")
            .replace("&apos;", "'")
            .replace("&amp;", "&");
        (!text.is_empty()).then_some(text)
    };
    let target = PathBuf::from(value("TargetUrl")?);
    Some(
        target
            .join("FileHistory")
            .join(value("TargetBackupStorePath")?),
    )
}

/// The store repeats the folders of each drive and adds the time to the names of files. It has
/// no states of folders.
fn kept_in(store: &Path, path: &Path) -> Vec<Version> {
    let (Some(letter), Some(folder)) = (native::drive_letter(path), path.parent()) else {
        return Vec::new();
    };
    let inside: PathBuf = folder
        .components()
        .filter(|part| matches!(part, Component::Normal(_)))
        .collect();
    let name = name_of(path);
    let Ok(kept) = std::fs::read_dir(store.join(letter.to_string()).join(inside)) else {
        return Vec::new();
    };
    kept.filter_map(|entry| {
        let entry = entry.ok()?;
        let taken = history_time(&path_text(entry.file_name()), &name)?;
        version(entry.path(), name.clone(), taken).filter(|version| version.size.is_some())
    })
    .collect()
}

/// `说明 (2026_12_30 11_22_33 UTC).txt` is a state of `说明.txt`.
fn history_time(kept: &str, name: &str) -> Option<TimestampMs> {
    let path = Path::new(name);
    let stem = path.file_stem()?.to_string_lossy();
    let end = name.get(stem.len()..)?;
    let start = kept.get(..stem.len())?;
    let rest = kept.get(stem.len()..)?;
    let (stamp, tail) = rest.split_at_checked(rest.len().checked_sub(end.len())?)?;
    let same = |a: &str, b: &str| a.to_lowercase() == b.to_lowercase();
    if !same(start, &stem) || !same(tail, end) {
        return None;
    }
    let stamp = stamp.strip_prefix(" (")?.strip_suffix(" UTC)")?;
    let (date, clock) = stamp.split_once(' ')?;
    utc(&numbers(date, '_')?, &numbers(clock, '_')?)
}

fn numbers(text: &str, between: char) -> Option<[i64; 3]> {
    let mut parts = text.split(between).map(|part| part.parse().ok());
    let numbers = [parts.next()??, parts.next()??, parts.next()??];
    parts.next().is_none().then_some(numbers)
}

fn utc(&[year, month, day]: &[i64; 3], &[hour, minute, second]: &[i64; 3]) -> Option<TimestampMs> {
    let valid = (1601..=9999).contains(&year)
        && (1..=12).contains(&month)
        && (1..=31).contains(&day)
        && (0..24).contains(&hour)
        && (0..60).contains(&minute)
        && (0..60).contains(&second);
    // Counts the days in years that begin in March, so that the leap day comes last.
    let (year, month) = if month > 2 {
        (year, month - 3)
    } else {
        (year - 1, month + 9)
    };
    let days = 365 * year + year / 4 - year / 100 + year / 400 + (153 * month + 2) / 5 + day - 1;
    const TO_1970: i64 = 719_468;
    valid.then_some((((days - TO_1970) * 24 + hour) * 60 + minute) * 60_000 + second * 1000)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{Folder, windows_only};
    use gf_contracts::path_from_text;
    use std::os::windows::ffi::OsStringExt;

    #[test]
    fn names_of_snapshots_tell_their_time() {
        assert_eq!(snapshot_time("@GMT-1970.01.01-00.00.00"), Some(0));
        assert_eq!(
            snapshot_time("@GMT-2026.12.30-11.22.33"),
            Some(1_798_629_753_000)
        );
        assert_eq!(
            snapshot_time("@GMT-2024.02.29-00.00.00"),
            Some(1_709_164_800_000)
        );
        for wrong in ["2026.12.30-11.22.33", "@GMT-2026.13.30-11.22.33", "@GMT-a"] {
            assert_eq!(snapshot_time(wrong), None, "{wrong}");
        }
    }

    #[test]
    fn the_answer_of_a_server_is_split_into_names() {
        let mut answer = vec![2, 0, 0, 0, 2, 0, 0, 0, 102, 0, 0, 0];
        let names = "@GMT-2026.12.30-11.22.33\0@GMT-2026.12.29-11.22.33\0\0";
        answer.extend(names.encode_utf16().flat_map(u16::to_le_bytes));
        assert_eq!(
            tokens(&answer),
            ["@GMT-2026.12.30-11.22.33", "@GMT-2026.12.29-11.22.33"]
        );
        assert!(tokens(&[0; 12]).is_empty() && tokens(&[]).is_empty());
    }

    #[test]
    fn every_place_is_reached_through_a_share() {
        let network = |letter| (letter == 'Z').then(|| PathBuf::from(r"\\nas\公共\资料"));
        let place = |path: &str| {
            let (share, inside) = shared_place(Path::new(path), &network).unwrap();
            [share, inside].map(|part| part.to_string_lossy().into_owned())
        };
        assert_eq!(place(r"D:\工作\a.txt"), [r"\\localhost\D$\", r"工作\a.txt"]);
        assert_eq!(place(r"\\nas\公共\a"), [r"\\nas\公共\", "a"]);
        assert_eq!(place(r"Z:\b.txt"), [r"\\nas\公共\", r"资料\b.txt"]);
        assert_eq!(shared_place(Path::new("a"), &network), None);
    }

    #[test]
    fn the_configuration_names_the_store() {
        let text = "<Target><TargetUrl>F:\\</TargetUrl><TargetBackupStorePath>\
            甲 &amp; 乙\\PC\\Data</TargetBackupStorePath></Target>";
        let expected = Some(PathBuf::from("F:\\FileHistory\\甲 & 乙\\PC\\Data"));
        assert_eq!(store(text), expected);
        assert_eq!(store("<Target><TargetUrl></TargetUrl></Target>"), None);
        let mut wide = vec![0xFF, 0xFE];
        wide.extend(text.encode_utf16().flat_map(u16::to_le_bytes));
        assert_eq!(store(&decoded(&wide)), expected);
    }

    #[test]
    fn states_in_the_file_history_are_found_by_name() {
        let folder = Folder::new("versions");
        for name in [
            "说明 (2026_12_30 11_22_33 UTC).txt",
            "说明 (2026_12_29 08_00_00 UTC).txt",
            "说明 (副本).txt",
            "说明书 (2026_12_29 08_00_00 UTC).txt",
            "说明 (2026_12_29 08_00_00 UTC).log",
        ] {
            folder.file(&format!("D\\工作\\{name}"), name.as_bytes());
        }
        let mut found = kept_in(folder.path(), Path::new("d:\\工作\\说明.TXT"));
        found.sort_by_key(|version| version.taken_ms);
        let times: Vec<_> = found.iter().map(|version| version.taken_ms).collect();
        assert_eq!(times, [1_798_531_200_000, 1_798_629_753_000]);
        assert!(found.iter().all(|version| version.name == "说明.TXT"));
        assert!(kept_in(folder.path(), Path::new("E:\\没有\\a")).is_empty());
    }

    #[test]
    fn only_states_that_differ_from_a_newer_one_stay() {
        let state = |taken_ms, modified_ms, size| Version {
            path: String::new(),
            name: String::new(),
            taken_ms,
            modified_ms,
            size,
        };
        let taken = |all: Vec<Version>, now| {
            let kept = distinct(all, now).into_iter();
            kept.map(|version| version.taken_ms).collect::<Vec<_>>()
        };
        let files = vec![
            state(1, 10, Some(5.0)),
            state(4, 40, Some(5.0)),
            state(3, 20, Some(5.0)),
            state(2, 10, Some(5.0)),
        ];
        // The newest one is what the file is now.
        assert_eq!(taken(files, Some((40, Some(5.0)))), [3, 2]);
        let folders = vec![state(1, 10, None), state(2, 10, None)];
        assert_eq!(taken(folders, Some((10, None))), [2, 1]);
    }

    #[test]
    fn an_item_without_versions_has_an_empty_list() {
        let folder = Folder::new("versions-none");
        let file = folder.file("a.txt", b"1");
        let versions = |path| versions(path, &CancelToken::new());
        assert!(versions(file).unwrap().versions.is_empty());
        assert!(versions(PathBuf::new()).is_err());
    }

    #[test]
    fn a_version_whose_name_is_no_text_can_be_opened() {
        // Wine cannot store such a name.
        if !windows_only("a version whose name is no text") {
            return;
        }
        let folder = Folder::new("versions-names");
        let file = folder.path().join(OsString::from_wide(&[0xD800, 0x61]));
        std::fs::write(&file, b"1").unwrap();
        let found = version(file.clone(), name_of(&file), 1).unwrap();
        assert_eq!(found.name, "<D800>a");
        assert_eq!(path_from_text(&found.path), file);
        // Two such names are not the same.
        let kept = "<D800>a (2026_12_30 11_22_33 UTC)";
        assert!(history_time(kept, "<D800>a").is_some());
        assert!(history_time(kept, "<D801>a").is_none());
    }

    #[test]
    fn a_drive_that_does_not_answer_can_be_given_up() {
        let hangs: Source = |_| {
            std::thread::sleep(Duration::from_secs(3));
            Vec::new()
        };
        let answers: Source = |path| {
            let kept = Version {
                path: path_text(path),
                name: "a".into(),
                taken_ms: 1,
                modified_ms: 1,
                size: None,
            };
            vec![kept]
        };
        let start = Instant::now();
        let stop = CancelToken::new();
        let later = {
            let stop = stop.clone();
            std::thread::spawn(move || {
                std::thread::sleep(Duration::from_millis(100));
                stop.cancel();
            })
        };
        let stopped = collect(Path::new("a"), [hangs, answers], PATIENCE, &stop);
        assert_eq!(stopped.unwrap_err().code, ErrorCode::Cancelled);
        assert!(start.elapsed() < Duration::from_millis(300));
        later.join().unwrap();
        // Without a stop the other source is shown after a while.
        let patience = Duration::from_millis(100);
        let found = collect(
            Path::new("a"),
            [hangs, answers],
            patience,
            &CancelToken::new(),
        );
        assert_eq!(found.unwrap().len(), 1);
    }
}
