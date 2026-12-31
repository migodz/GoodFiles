//! What the properties show at once: type, times and attributes.

use crate::asked::{Asked, Late};
use crate::folder::{Entry, Times, in_folders};
use crate::{items, native, sta};
use gf_contracts::shell::{GetFacts, ItemFacts};
use gf_contracts::{ErrorCode, ErrorInfo, TimestampMs, path_text};
use gf_runtime::{Builder, CancelToken, Result};
use std::collections::HashMap;
use std::ffi::OsString;
use std::fs::Metadata;
use std::ops::ControlFlow;
use std::os::windows::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::time::Duration;
use windows::Win32::Storage::FileSystem::{
    FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_HIDDEN, FILE_ATTRIBUTE_NORMAL,
    FILE_ATTRIBUTE_READONLY, FILE_FLAGS_AND_ATTRIBUTES,
};
use windows::Win32::UI::Shell::{
    SHFILEINFOW, SHGFI_TYPENAME, SHGFI_USEFILEATTRIBUTES, SHGetFileInfoW,
};
use windows::core::HSTRING;

pub fn register(builder: &mut Builder, asked: &Asked) {
    let asked = asked.clone();
    builder.command::<GetFacts>(move |context, params| {
        let paths = items::paths(context, &params.items)?;
        // What was not compared in that time may differ, and is left out like what does.
        let late = Late::after(PATIENCE, NOTHING);
        asked.answer::<GetFacts>(context, Some(late), |stop| {
            let stop = stop.clone();
            // Names of types come from the shell.
            sta::run(move || facts(&paths, &stop))
        })
    });
}

/// A dialog shows something after this time at the latest, and a drive is not kept busy any longer
/// for one that has closed. Items of one folder never need it: 100,000 take half a second.
pub const PATIENCE: Duration = Duration::from_secs(5);

const NOTHING: ItemFacts = ItemFacts {
    type_name: None,
    created_ms: None,
    modified_ms: None,
    accessed_ms: None,
    read_only: None,
    hidden: None,
};

fn facts(paths: &[PathBuf], stop: &CancelToken) -> Result<ItemFacts> {
    let mut types = HashMap::new();
    let mut common: Option<ItemFacts> = None;
    each_stamp(paths, stop, |path, stamp| {
        let next = of_one(path, &stamp, &mut types);
        let same = match common.take() {
            Some(before) => shared(before, next),
            None => next,
        };
        let differs = nothing(&same);
        common = Some(same);
        // The further items cannot make anything equal again.
        if differs {
            ControlFlow::Break(())
        } else {
            ControlFlow::Continue(())
        }
    })?;
    common.ok_or(ErrorCode::InvalidRequest.into())
}

/// What the file system says about an item.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Stamp {
    pub attributes: u32,
    pub folder: bool,
    /// Leads to another place.
    pub link: bool,
    pub times: Times,
}

impl From<&Metadata> for Stamp {
    fn from(item: &Metadata) -> Self {
        Self {
            attributes: item.file_attributes(),
            folder: item.file_attributes() & FILE_ATTRIBUTE_DIRECTORY.0 != 0,
            link: item.is_symlink(),
            times: Times {
                created: item.creation_time(),
                modified: item.last_write_time(),
                accessed: item.last_access_time(),
            },
        }
    }
}

impl From<&Entry> for Stamp {
    fn from(entry: &Entry) -> Self {
        Self {
            attributes: entry.attributes,
            folder: entry.folder,
            link: entry.link,
            times: entry.times,
        }
    }
}

/// Links are not followed. Ends early when `found` breaks off.
pub fn each_stamp(
    paths: &[PathBuf],
    stop: &CancelToken,
    mut found: impl FnMut(&Path, Stamp) -> ControlFlow<()>,
) -> Result<()> {
    let together = in_folders(paths, stop, |path, entry| found(path, Stamp::from(&entry)));
    let ControlFlow::Continue(others) = together? else {
        return Ok(());
    };
    for path in others {
        stop.check()?;
        let item = std::fs::symlink_metadata(path)
            .map_err(|cause| ErrorInfo::from_io(&cause).at(path_text(path)))?;
        if found(path, Stamp::from(&item)).is_break() {
            return Ok(());
        }
    }
    Ok(())
}

fn of_one(
    path: &Path,
    stamp: &Stamp,
    types: &mut HashMap<Option<OsString>, Option<String>>,
) -> ItemFacts {
    // Drives have names of their own; every folder is of one type.
    let drive = native::whole_drive(path).is_some();
    let type_name = if drive {
        type_name(path, None)
    } else {
        let extension = (!stamp.folder).then(|| {
            let extension = path.extension().unwrap_or_default();
            extension.to_ascii_lowercase()
        });
        let known = types.entry(extension.clone());
        known
            .or_insert_with(|| match extension {
                None => type_name(Path::new("a"), Some(FILE_ATTRIBUTE_DIRECTORY)),
                Some(extension) => {
                    let mut name = PathBuf::from("a");
                    name.set_extension(extension);
                    type_name(&name, Some(FILE_ATTRIBUTE_NORMAL))
                }
            })
            .clone()
    };
    ItemFacts {
        type_name,
        created_ms: time(stamp.times.created),
        modified_ms: time(stamp.times.modified),
        accessed_ms: time(stamp.times.accessed),
        read_only: Some(stamp.attributes & FILE_ATTRIBUTE_READONLY.0 != 0),
        hidden: Some(stamp.attributes & FILE_ATTRIBUTE_HIDDEN.0 != 0),
    }
}

fn shared(a: ItemFacts, b: ItemFacts) -> ItemFacts {
    fn same<T: PartialEq>(a: Option<T>, b: Option<T>) -> Option<T> {
        a.filter(|a| b.as_ref() == Some(a))
    }
    ItemFacts {
        type_name: same(a.type_name, b.type_name),
        created_ms: same(a.created_ms, b.created_ms),
        modified_ms: same(a.modified_ms, b.modified_ms),
        accessed_ms: same(a.accessed_ms, b.accessed_ms),
        read_only: same(a.read_only, b.read_only),
        hidden: same(a.hidden, b.hidden),
    }
}

fn nothing(facts: &ItemFacts) -> bool {
    facts.type_name.is_none()
        && facts.created_ms.is_none()
        && facts.modified_ms.is_none()
        && facts.accessed_ms.is_none()
        && facts.read_only.is_none()
        && facts.hidden.is_none()
}

/// Name of a type in the language of Windows. With `attributes` the path only stands for its
/// type and does not have to exist. Needs an apartment.
pub fn type_name(path: &Path, attributes: Option<FILE_FLAGS_AND_ATTRIBUTES>) -> Option<String> {
    let mut info = SHFILEINFOW::default();
    let mut flags = SHGFI_TYPENAME;
    if attributes.is_some() {
        flags |= SHGFI_USEFILEATTRIBUTES;
    }
    // SAFETY: the text and `info` live until the call returns, and the size is that of `info`.
    let found = unsafe {
        SHGetFileInfoW(
            &HSTRING::from(path.as_os_str()),
            attributes.unwrap_or_default(),
            Some(&mut info),
            size_of::<SHFILEINFOW>() as u32,
            flags,
        )
    };
    let name = items::text(&info.szTypeName);
    (found != 0 && !name.is_empty()).then_some(name)
}

/// From 100 ns since 1601 to the time of the contract. File systems that do not keep a time
/// say 0.
pub fn time(ticks: u64) -> Option<TimestampMs> {
    const MS_TO_1970: i64 = 11_644_473_600_000;
    (ticks != 0).then(|| (ticks / 10_000).cast_signed() - MS_TO_1970)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::Folder;
    use std::os::windows::ffi::OsStrExt;

    #[test]
    fn times_are_counted_from_1970() {
        assert_eq!(time(0), None);
        assert_eq!(time(116_444_736_000_000_000), Some(0));
        assert_eq!(time(116_444_736_000_000_000 + 25_000), Some(2));
        assert_eq!(time(116_444_736_000_000_000 - 10_000), Some(-1));
    }

    fn ask(paths: &[PathBuf]) -> Result<ItemFacts> {
        let paths = paths.to_vec();
        sta::run(move || facts(&paths, &CancelToken::new()))
    }

    #[test]
    fn values_that_differ_are_left_out() {
        let folder = Folder::new("facts");
        let (a, b) = (folder.file("甲.txt", b"1"), folder.file("乙.log", b"2"));
        let mut permissions = std::fs::metadata(&b).unwrap().permissions();
        permissions.set_readonly(true);
        std::fs::set_permissions(&b, permissions.clone()).unwrap();

        let both = ask(&[a.clone(), b.clone()]).unwrap();
        assert_eq!((both.read_only, both.hidden), (None, Some(false)));
        let one = ask(&[a]).unwrap();
        assert_eq!(one.read_only, Some(false));
        assert!(one.modified_ms.is_some());

        #[expect(clippy::permissions_set_readonly_false, reason = "Windows only")]
        permissions.set_readonly(false);
        std::fs::set_permissions(&b, permissions).unwrap();
    }

    #[test]
    fn an_item_that_is_gone_is_named() {
        let path = PathBuf::from("C:\\没有这个文件夹\\文件");
        let error = ask(&[path]).unwrap_err();
        assert_eq!(error.code, ErrorCode::NotFound);
        assert_eq!(error.path.as_deref(), Some("C:\\没有这个文件夹\\文件"));
    }

    #[test]
    fn long_paths_and_folders_have_facts() {
        let folder = Folder::new("facts-long");
        let long = folder.long_file();
        assert!(long.as_os_str().encode_wide().count() > 260);
        let found = ask(&[long.clone(), long.parent().unwrap().to_owned()]).unwrap();
        assert_eq!(found.hidden, Some(false));
    }

    #[test]
    fn many_items_of_a_folder_are_read_at_once_and_say_the_same() {
        let folder = Folder::new("facts-many");
        let mut paths: Vec<_> = (0..40)
            .map(|number| folder.file(&format!("资料\\{number}.txt"), b"1"))
            .collect();
        paths.push(paths[0].parent().unwrap().to_owned());
        paths.push(folder.path().join("资料\\没有.txt"));
        let mut stamps = HashMap::new();
        let others = in_folders(&paths, &CancelToken::new(), |path, entry| {
            stamps.insert(path.to_owned(), Stamp::from(&entry));
            ControlFlow::Continue(())
        });
        let ControlFlow::Continue(mut others) = others.unwrap() else {
            panic!("nobody broke off");
        };
        // The folder itself is alone in its own one, and the last file does not exist.
        others.sort_unstable();
        assert_eq!(others, [&*paths[40], &*paths[41]]);
        for path in &paths[..40] {
            let mut itself = Stamp::from(&std::fs::symlink_metadata(path).unwrap());
            // Windows writes the last use into the folder up to an hour later.
            itself.times.accessed = stamps[path].times.accessed;
            assert_eq!(stamps[path], itself);
        }
        let error = ask(&paths).unwrap_err();
        assert_eq!(error.code, ErrorCode::NotFound);
        assert_eq!(error.path.as_deref(), paths[41].to_str());
        assert_eq!(ask(&paths[..40]).unwrap().hidden, Some(false));
    }

    #[test]
    fn nothing_is_read_after_a_stop() {
        let folder = Folder::new("facts-stop");
        let paths: Vec<_> = (0..40)
            .map(|number| folder.file(&number.to_string(), b""))
            .collect();
        // Before the folder is read, while it is, and while items are asked themselves.
        for (items, after) in [(&paths[..], 0), (&paths[..], 1), (&paths[..2], 1)] {
            let stop = CancelToken::new();
            let mut seen = 0;
            if after == 0 {
                stop.cancel();
            }
            let result = each_stamp(items, &stop, |_, _| {
                seen += 1;
                stop.cancel();
                ControlFlow::Continue(())
            });
            assert_eq!(result, Err(ErrorCode::Cancelled.into()));
            assert_eq!(seen, after);
        }
    }
}
