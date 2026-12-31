//! Information inside files, such as title and authors, through the property handlers of
//! Windows and of installed applications.
//!
//! A handler may write straight into the file and stop half way. It therefore only gets a copy,
//! see [`crate::replace`].

use crate::asked::{Asked, Late};
use crate::facts::{PATIENCE, Stamp, each_stamp};
use crate::items;
use crate::native::{self, only_online};
use crate::replace::{Replacer, Workplace, storage_error};
use crate::sta;
use gf_contracts::ErrorCode;
use gf_contracts::shell::{
    DetailFailures, DetailField, FileDetail, FileDetails, GetFileDetails, SetDetails,
};
use gf_runtime::{Builder, CancelToken, Result};
use std::ops::ControlFlow;
use std::path::{Path, PathBuf};
use windows::Win32::Foundation::{INPLACE_S_TRUNCATED, PROPERTYKEY, S_OK};
use windows::Win32::Storage::EnhancedStorage::{
    PKEY_Author, PKEY_Comment, PKEY_Copyright, PKEY_Keywords, PKEY_Rating, PKEY_Subject, PKEY_Title,
};
use windows::Win32::Storage::FileSystem::FILE_ATTRIBUTE_READONLY;
use windows::Win32::System::Com::CoTaskMemFree;
use windows::Win32::System::Com::StructuredStorage::{
    InitPropVariantFromStringVector, PROPVARIANT, PropVariantToStringVectorAlloc,
    PropVariantToUInt32,
};
use windows::Win32::UI::Shell::PropertiesSystem::{
    GPS_READWRITE, IPropertyStore, IPropertyStoreCapabilities, PSCoerceToCanonicalValue,
    SHGetPropertyStoreFromParsingName,
};
use windows::core::{HSTRING, Interface, PCWSTR, PWSTR};

/// `SetFileDetails::items`.
const MOST_ITEMS: usize = 100;
/// Files are read by this many threads at once.
const THREADS: usize = 4;

const FIELDS: [DetailField; 7] = [
    DetailField::Title,
    DetailField::Subject,
    DetailField::Authors,
    DetailField::Keywords,
    DetailField::Comments,
    DetailField::Copyright,
    DetailField::Rating,
];

pub fn register(builder: &mut Builder, asked: &Asked, replacer: &Replacer) {
    let asked = asked.clone();
    builder.command::<GetFileDetails>(move |context, params| {
        let paths = items::paths(context, &params.items)?;
        // Nobody edits as many files at once as take longer: they count as nothing to edit.
        let late = Late::after(PATIENCE, EMPTY);
        asked.answer::<GetFileDetails>(context, Some(late), move |stop| {
            read(&paths, stop, &Store::open)
        })
    });
    let replacer = replacer.clone();
    builder.ordered::<SetDetails>(
        "shell.setFileDetails",
        |_| 0,
        move |context, params| {
            if params.items.len() > MOST_ITEMS || !valid(&params.details) {
                return Err(ErrorCode::InvalidRequest.into());
            }
            let paths = items::paths(context, &params.items)?;
            let replacer = replacer.clone();
            sta::run(move || {
                let changes = paths
                    .iter()
                    .map(|path| change(&replacer, path, &params.details, &Store::open));
                Ok(DetailFailures {
                    failures: changes.filter_map(Result::err).collect(),
                })
            })
        },
    );
}

/// Every field once, and a rating of the usual scale.
fn valid(details: &[FileDetail]) -> bool {
    let fields: Vec<_> = details.iter().map(field).collect();
    let once = (1..fields.len()).all(|index| !fields[..index].contains(&fields[index]));
    let rating = |detail: &FileDetail| !matches!(detail, FileDetail::Rating(6..));
    !fields.is_empty() && once && details.iter().all(rating)
}

/// How the contents of a file are opened. The tests have a kind of file of their own.
trait Opener<P: Properties>: Fn(&Path) -> Result<P> + Clone + Send + 'static {}
impl<P: Properties, F: Fn(&Path) -> Result<P> + Clone + Send + 'static> Opener<P> for F {}

fn read<P: Properties>(
    paths: &[PathBuf],
    stop: &CancelToken,
    open: &impl Opener<P>,
) -> Result<FileDetails> {
    // The folders tell at once whether there is something that cannot be edited.
    let mut all = true;
    let looked = each_stamp(paths, stop, |_, stamp| {
        all = stamp.can_edit();
        if all {
            ControlFlow::Continue(())
        } else {
            ControlFlow::Break(())
        }
    });
    looked?;
    if !all {
        return Ok(EMPTY);
    }
    let part = paths.len().div_ceil(THREADS);
    let nothing = CancelToken::new();
    let readers: Vec<_> = paths
        .chunks(part)
        .map(|part| {
            let (part, open) = (part.to_vec(), open.clone());
            let (stop, nothing) = (stop.clone(), nothing.clone());
            std::thread::spawn(move || {
                sta::run(move || {
                    let going = |_: &&PathBuf| !stop.is_cancelled() && !nothing.is_cancelled();
                    let files = part.iter().take_while(going);
                    let found = common(files.map(|path| editable(path, &open)));
                    if found.details.is_empty() {
                        // Nothing that the others find can change that.
                        nothing.cancel();
                    }
                    Ok(found)
                })
            })
        })
        .collect();
    let mut parts = Vec::new();
    for reader in readers {
        let read = reader.join().map_err(|_| ErrorCode::Internal)?;
        parts.push(read?);
    }
    stop.check()?;
    if nothing.is_cancelled() {
        return Ok(EMPTY);
    }
    Ok(parts.into_iter().reduce(both).unwrap_or(EMPTY))
}

const EMPTY: FileDetails = FileDetails {
    details: Vec::new(),
    mixed: Vec::new(),
};

/// Stops at the first item with nothing to edit.
fn common(items: impl Iterator<Item = Vec<FileDetail>>) -> FileDetails {
    let mut result: Option<FileDetails> = None;
    for details in items {
        let next = FileDetails { details, ..EMPTY };
        let joined = match result {
            Some(result) => both(result, next),
            None => next,
        };
        if joined.details.is_empty() {
            return EMPTY;
        }
        result = Some(joined);
    }
    result.unwrap_or(EMPTY)
}

/// The fields that both have, with the values of `first`.
fn both(mut first: FileDetails, second: FileDetails) -> FileDetails {
    let mut mixed = Vec::new();
    first.details.retain(|detail| {
        let field = field(detail);
        let other = second
            .details
            .iter()
            .find(|other| self::field(other) == field);
        let differs = other.is_some_and(|other| other != detail);
        if differs || first.mixed.contains(&field) || second.mixed.contains(&field) {
            mixed.push(field);
        }
        other.is_some()
    });
    mixed.retain(|field| {
        first
            .details
            .iter()
            .any(|detail| self::field(detail) == *field)
    });
    first.mixed = mixed;
    first
}

impl Stamp {
    /// Whether the contents can be changed as far as the folder knows. A file that is not on
    /// this computer is not downloaded for it, and a link has no contents of its own.
    fn can_edit(&self) -> bool {
        !self.folder
            && !self.link
            && self.attributes & FILE_ATTRIBUTE_READONLY.0 == 0
            && !only_online(self.attributes)
    }
}

fn editable<P: Properties>(path: &Path, open: &impl Opener<P>) -> Vec<FileDetail> {
    let Ok(file) = open(path) else {
        return Vec::new();
    };
    let fields = FIELDS.into_iter().filter(|field| file.can_write(*field));
    fields.filter_map(|field| file.get(field).ok()).collect()
}

fn change<P: Properties>(
    replacer: &Replacer,
    path: &Path,
    details: &[FileDetail],
    open: &impl Opener<P>,
) -> Result<()> {
    items::is_here(path)?;
    replacer.rewrite(path, Workplace::Apart, |copy| write(copy, details, open))
}

/// Has nothing to do with the original, so that it can run in another process one day.
fn write<P: Properties>(copy: &Path, details: &[FileDetail], open: &impl Opener<P>) -> Result<()> {
    let file = open(copy)?;
    for detail in details {
        if !file.can_write(field(detail)) {
            return Err(ErrorCode::Unsupported.into());
        }
        file.set(detail)?;
    }
    file.commit()?;
    drop(file);
    // Some handlers leave out what the format cannot hold and report success.
    let file = open(copy)?;
    for detail in details {
        if !same(&file.get(field(detail))?, detail) {
            return Err(ErrorCode::Unsupported.into());
        }
    }
    Ok(())
}

/// Handlers may trim texts and sort keywords.
fn same(stored: &FileDetail, wanted: &FileDetail) -> bool {
    let words = |words: &[String]| {
        let words = words.iter().map(|word| word.trim());
        let mut words: Vec<_> = words.filter(|word| !word.is_empty()).collect();
        words.sort_unstable();
        words.dedup();
        words.join("\0")
    };
    let text = |text: &str| text.replace("\r\n", "\n").trim().to_owned();
    match (stored, wanted) {
        (FileDetail::Authors(a), FileDetail::Authors(b))
        | (FileDetail::Keywords(a), FileDetail::Keywords(b)) => words(a) == words(b),
        (FileDetail::Title(a), FileDetail::Title(b))
        | (FileDetail::Subject(a), FileDetail::Subject(b))
        | (FileDetail::Comments(a), FileDetail::Comments(b))
        | (FileDetail::Copyright(a), FileDetail::Copyright(b)) => text(a) == text(b),
        (a, b) => a == b,
    }
}

fn field(detail: &FileDetail) -> DetailField {
    match detail {
        FileDetail::Title(_) => DetailField::Title,
        FileDetail::Subject(_) => DetailField::Subject,
        FileDetail::Authors(_) => DetailField::Authors,
        FileDetail::Keywords(_) => DetailField::Keywords,
        FileDetail::Comments(_) => DetailField::Comments,
        FileDetail::Copyright(_) => DetailField::Copyright,
        FileDetail::Rating(_) => DetailField::Rating,
    }
}

fn key(field: DetailField) -> &'static PROPERTYKEY {
    match field {
        DetailField::Title => &PKEY_Title,
        DetailField::Subject => &PKEY_Subject,
        DetailField::Authors => &PKEY_Author,
        DetailField::Keywords => &PKEY_Keywords,
        DetailField::Comments => &PKEY_Comment,
        DetailField::Copyright => &PKEY_Copyright,
        DetailField::Rating => &PKEY_Rating,
    }
}

/// Windows counts to 99. These are the limits that it uses to draw stars.
fn stars(rating: u32) -> u8 {
    match rating {
        0 => 0,
        1..=12 => 1,
        13..=37 => 2,
        38..=62 => 3,
        63..=87 => 4,
        _ => 5,
    }
}

fn rating(stars: u8) -> u32 {
    match stars {
        0 => 0,
        1 => 1,
        5.. => 99,
        stars => (u32::from(stars) - 1) * 25,
    }
}

/// The values of one file, opened for writing. Nothing is written before `commit`.
trait Properties {
    fn can_write(&self, field: DetailField) -> bool;
    fn get(&self, field: DetailField) -> Result<FileDetail>;
    fn set(&self, detail: &FileDetail) -> Result<()>;
    fn commit(&self) -> Result<()>;
}

/// Through the handler for the type of the file, which may be code of another application. It
/// runs in this process and takes it along when it crashes. The file is safe also then, because
/// only a copy is written.
struct Store(IPropertyStore);

impl Store {
    fn open(path: &Path) -> Result<Self> {
        let name = HSTRING::from(path.as_os_str());
        // SAFETY: the text lives until the call returns.
        let store = unsafe { SHGetPropertyStoreFromParsingName(&name, None, GPS_READWRITE) };
        store
            .map(Self)
            .map_err(|cause| match storage_error(&cause) {
                // Windows has no handler that writes this type.
                error if error.code == ErrorCode::Internal => ErrorCode::Unsupported.into(),
                error => error,
            })
    }
}

impl Properties for Store {
    /// Handlers that do not tell can write everything.
    fn can_write(&self, field: DetailField) -> bool {
        let Ok(capabilities) = self.0.cast::<IPropertyStoreCapabilities>() else {
            return true;
        };
        // SAFETY: the key is a constant.
        unsafe { capabilities.IsPropertyWritable(key(field)) == S_OK }
    }

    fn get(&self, field: DetailField) -> Result<FileDetail> {
        // SAFETY: the key is a constant.
        let value =
            unsafe { self.0.GetValue(key(field)) }.map_err(|cause| storage_error(&cause))?;
        let one = || texts(&value).join("; ");
        Ok(match field {
            DetailField::Title => FileDetail::Title(one()),
            DetailField::Subject => FileDetail::Subject(one()),
            DetailField::Authors => FileDetail::Authors(texts(&value)),
            DetailField::Keywords => FileDetail::Keywords(texts(&value)),
            DetailField::Comments => FileDetail::Comments(one()),
            DetailField::Copyright => FileDetail::Copyright(one()),
            DetailField::Rating => {
                // SAFETY: the value lives until the call returns.
                let rating = unsafe { PropVariantToUInt32(&value) };
                FileDetail::Rating(stars(rating.unwrap_or(0)))
            }
        })
    }

    fn set(&self, detail: &FileDetail) -> Result<()> {
        let mut value = value(detail).map_err(|cause| storage_error(&cause))?;
        // SAFETY: the key and the value live until the calls return. The method of the binding
        // hides that a value was cut off.
        let result = unsafe {
            PSCoerceToCanonicalValue(key(field(detail)), &mut value)
                .map_err(|cause| storage_error(&cause))?;
            let store = Interface::as_raw(&self.0);
            let value = (&raw const value).cast();
            (Interface::vtable(&self.0).SetValue)(store, key(field(detail)), value)
        };
        if result == INPLACE_S_TRUNCATED {
            return Err(ErrorCode::TooLarge.into());
        }
        result.ok().map_err(|cause| storage_error(&cause))
    }

    fn commit(&self) -> Result<()> {
        // SAFETY: a plain call.
        unsafe { self.0.Commit() }.map_err(|cause| storage_error(&cause))
    }
}

/// Empty values take the property out of the file.
fn value(detail: &FileDetail) -> windows::core::Result<PROPVARIANT> {
    let list = |texts: &[String]| {
        let texts = texts.iter().map(|text| text.trim());
        let texts = texts.filter(|text| !text.is_empty()).map(HSTRING::from);
        let texts: Vec<_> = texts.collect();
        if texts.is_empty() {
            return Ok(PROPVARIANT::default());
        }
        let pointers: Vec<_> = texts.iter().map(|text| PCWSTR(text.as_ptr())).collect();
        // SAFETY: the texts live until the call returns; it copies them.
        unsafe { InitPropVariantFromStringVector(Some(&pointers)) }
    };
    match detail {
        FileDetail::Title(text)
        | FileDetail::Subject(text)
        | FileDetail::Comments(text)
        | FileDetail::Copyright(text) => Ok(if text.is_empty() {
            PROPVARIANT::default()
        } else {
            PROPVARIANT::from(text.as_str())
        }),
        FileDetail::Authors(texts) | FileDetail::Keywords(texts) => list(texts),
        FileDetail::Rating(0) => Ok(PROPVARIANT::default()),
        FileDetail::Rating(stars) => Ok(PROPVARIANT::from(rating(*stars))),
    }
}

/// One text, or a list of them.
fn texts(value: &PROPVARIANT) -> Vec<String> {
    let mut list: *mut PWSTR = std::ptr::null_mut();
    let mut count = 0;
    if value.is_empty() {
        return Vec::new();
    }
    // SAFETY: on success `list` has `count` texts, all allocated for the caller.
    unsafe {
        if PropVariantToStringVectorAlloc(value, &mut list, &mut count).is_err() || list.is_null() {
            return Vec::new();
        }
        let texts = std::slice::from_raw_parts(list, count as usize).iter();
        let texts = texts.map(|text| native::owned(*text).to_string_lossy().into_owned());
        let texts = texts.collect();
        CoTaskMemFree(Some(list.cast_const().cast()));
        texts
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{Folder, on_wine, windows_only};
    use gf_contracts::ErrorInfo;
    use std::cell::RefCell;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use windows::Win32::Storage::FileSystem::{FILE_ATTRIBUTE_OFFLINE, SetFileAttributesW};

    fn title(text: &str) -> FileDetail {
        FileDetail::Title(text.into())
    }

    fn list(texts: &[&str]) -> Vec<String> {
        texts.iter().map(|text| (*text).to_owned()).collect()
    }

    #[test]
    fn several_items_show_what_they_have_in_common() {
        let items = [
            vec![
                title("a"),
                FileDetail::Rating(3),
                FileDetail::Comments("c".into()),
            ],
            vec![title("b"), FileDetail::Rating(3)],
            vec![FileDetail::Rating(4), title("a")],
        ];
        // Whichever way they are divided among the threads.
        for split in 1..3 {
            let (left, right) = items.split_at(split);
            let [left, right] = [left, right].map(|part| common(part.iter().cloned()));
            let result = both(left, right);
            assert_eq!(result.details, [title("a"), FileDetail::Rating(3)]);
            assert_eq!(result.mixed, [DetailField::Title, DetailField::Rating]);
        }
        let mut read = 0;
        let nothing = common(items.iter().chain([&Vec::new(), &items[0]]).map(|item| {
            read += 1;
            item.clone()
        }));
        assert!(nothing.details.is_empty() && nothing.mixed.is_empty());
        assert_eq!(read, 4);
    }

    #[test]
    fn requests_that_make_no_sense_are_refused() {
        assert!(valid(&[title("a"), FileDetail::Rating(5)]));
        assert!(!valid(&[FileDetail::Rating(6)]));
        assert!(!valid(&[title("a"), title("b")]));
        assert!(!valid(&[]));
    }

    #[test]
    fn stars_survive_the_scale_of_windows() {
        for count in 0..=5 {
            assert_eq!(stars(rating(count)), count);
        }
        assert_eq!([12, 13, 62, 63, 87, 88].map(stars), [1, 2, 3, 4, 4, 5]);
    }

    #[test]
    fn stored_values_may_be_tidied_but_not_lost() {
        let keywords = |texts: &[&str]| FileDetail::Keywords(list(texts));
        assert!(same(
            &keywords(&["b", "a"]),
            &keywords(&[" a", "b", "a", ""])
        ));
        assert!(!same(&keywords(&["a"]), &keywords(&["a", "b"])));
        assert!(same(&title("a"), &title("a ")));
        assert!(!same(&title(""), &title("a")));
        assert!(!same(&FileDetail::Rating(3), &FileDetail::Rating(4)));
    }

    #[test]
    fn values_keep_every_text() {
        let authors = list(&["王 晓", "Ann"]);
        let stored = value(&FileDetail::Authors(authors.clone())).unwrap();
        // Wine cannot read it back.
        if !on_wine() {
            assert_eq!(texts(&stored), authors);
        }
        assert!(
            value(&FileDetail::Keywords(list(&[" "])))
                .unwrap()
                .is_empty()
        );
        assert!(value(&FileDetail::Rating(0)).unwrap().is_empty());
    }

    /// A type of file that exists only here: its lines are a title and a rating. It can hold no
    /// rating above 3, leaves out comments without a word, and has no copyright.
    struct Pretended {
        path: PathBuf,
        values: RefCell<Vec<FileDetail>>,
    }

    impl Pretended {
        fn open(path: &Path) -> Result<Self> {
            let text = std::fs::read_to_string(path);
            let text = text.map_err(|cause| ErrorInfo::from_io(&cause))?;
            let mut lines = text.lines();
            if lines.next() != Some("values") {
                return Err(ErrorCode::Unsupported.into());
            }
            let value = |line: &str| match line.parse() {
                Ok(stars) => FileDetail::Rating(stars),
                Err(_) => title(line),
            };
            Ok(Self {
                path: path.to_owned(),
                values: RefCell::new(lines.map(value).collect()),
            })
        }
    }

    impl Properties for Pretended {
        fn can_write(&self, field: DetailField) -> bool {
            field != DetailField::Copyright
        }

        fn get(&self, field: DetailField) -> Result<FileDetail> {
            let values = self.values.borrow();
            let value = values.iter().find(|value| self::field(value) == field);
            Ok(value.cloned().unwrap_or(match field {
                DetailField::Comments => FileDetail::Comments(String::new()),
                DetailField::Rating => FileDetail::Rating(0),
                _ => title(""),
            }))
        }

        fn set(&self, detail: &FileDetail) -> Result<()> {
            if let FileDetail::Rating(4..) = detail {
                return Err(ErrorCode::TooLarge.into());
            }
            let mut values = self.values.borrow_mut();
            values.retain(|value| field(value) != field(detail));
            if field(detail) != DetailField::Comments {
                values.push(detail.clone());
            }
            Ok(())
        }

        fn commit(&self) -> Result<()> {
            let mut text = String::from("values\n");
            for value in &*self.values.borrow() {
                text += &match value {
                    FileDetail::Title(title) => format!("{title}\n"),
                    FileDetail::Rating(stars) => format!("{stars}\n"),
                    other => panic!("{other:?}"),
                };
            }
            std::fs::write(&self.path, text).unwrap();
            Ok(())
        }
    }

    fn change_with<P: Properties>(
        path: &Path,
        details: &[FileDetail],
        open: &impl Opener<P>,
    ) -> Result<()> {
        let records = Folder::new("details-records");
        let (path, details, open) = (path.to_owned(), details.to_vec(), open.clone());
        let replacer = Replacer::new(records.path());
        sta::run(move || change(&replacer, &path, &details, &open))
    }

    #[test]
    fn a_file_is_changed_completely_or_not_at_all() {
        let folder = Folder::new("details-all");
        let file = folder.file("a.x", b"values");
        let change = |details: &[FileDetail]| change_with(&file, details, &Pretended::open);
        change(&[title("a"), FileDetail::Rating(3)]).unwrap();
        let before = std::fs::read(&file).unwrap();
        for (wrong, expected) in [
            // Refused by the handler, before and while it writes.
            (FileDetail::Copyright("c".into()), ErrorCode::Unsupported),
            (FileDetail::Rating(4), ErrorCode::TooLarge),
            // Left out without a word.
            (FileDetail::Comments("c".into()), ErrorCode::Unsupported),
        ] {
            let failed = change(&[title("b"), wrong]).unwrap_err();
            assert_eq!(failed.code, expected);
            assert_eq!(failed.path.as_deref(), file.to_str());
            assert_eq!(std::fs::read(&file).unwrap(), before);
        }
        assert_eq!(std::fs::read_dir(folder.path()).unwrap().count(), 1);
    }

    #[test]
    fn only_files_with_contents_here_can_be_edited() {
        let folder = Folder::new("details-kinds");
        let file = std::fs::metadata(folder.file("a", b"")).unwrap();
        let plain = Stamp::from(&file);
        assert!(plain.can_edit());
        let with = |attributes| Stamp {
            attributes,
            ..plain
        };
        const OFFLINE: u32 = 0x1000;
        const RECALL_ON_OPEN: u32 = 0x4_0000;
        const RECALL_ON_DATA_ACCESS: u32 = 0x40_0000;
        for stamp in [
            with(FILE_ATTRIBUTE_READONLY.0),
            with(OFFLINE),
            with(RECALL_ON_OPEN),
            with(RECALL_ON_DATA_ACCESS),
            Stamp {
                folder: true,
                ..plain
            },
            Stamp {
                link: true,
                ..plain
            },
        ] {
            assert!(!stamp.can_edit(), "{stamp:?}");
        }
    }

    #[test]
    fn one_item_without_details_ends_the_reading() {
        let folder = Folder::new("details-end");
        let mut paths: Vec<_> = (0..200)
            .map(|number| folder.file(&format!("{number}.x"), b"values"))
            .collect();
        let opened = Arc::new(AtomicUsize::new(0));
        let count = opened.clone();
        let open = move |path: &Path| {
            count.fetch_add(1, Ordering::Relaxed);
            std::thread::sleep(std::time::Duration::from_millis(1));
            Pretended::open(path)
        };
        let all = read(&paths, &CancelToken::new(), &open).unwrap();
        assert_eq!(
            (all.details.len(), opened.swap(0, Ordering::Relaxed)),
            (6, 200)
        );
        // Its handler does not know the first file of the last thread.
        std::fs::write(&paths[150], "other").unwrap();
        let none = read(&paths, &CancelToken::new(), &open).unwrap();
        assert!(none.details.is_empty());
        assert!(opened.swap(0, Ordering::Relaxed) < 100);
        // The folder says it: no file has to be opened.
        paths.push(folder.path().to_owned());
        let none = read(&paths, &CancelToken::new(), &open).unwrap();
        assert!(none.details.is_empty());
        assert_eq!(opened.load(Ordering::Relaxed), 0);
    }

    #[test]
    fn reading_ends_soon_after_a_stop() {
        let folder = Folder::new("details-stop");
        let paths: Vec<_> = (0..100)
            .map(|number| folder.file(&format!("{number}.x"), b"values"))
            .collect();
        let stop = CancelToken::new();
        let opened = Arc::new(AtomicUsize::new(0));
        let (count, sent) = (opened.clone(), stop.clone());
        let open = move |path: &Path| {
            count.fetch_add(1, Ordering::Relaxed);
            sent.cancel();
            Pretended::open(path)
        };
        let result = read(&paths, &stop, &open);
        assert_eq!(result.unwrap_err().code, ErrorCode::Cancelled);
        assert!(opened.load(Ordering::Relaxed) <= THREADS);
    }

    #[test]
    fn a_file_that_is_only_online_is_not_opened() {
        if !windows_only("files that are not on this computer") {
            return;
        }
        let folder = Folder::new("details-offline");
        let file = folder.file("a.x", b"values");
        let name = HSTRING::from(file.as_os_str());
        // SAFETY: the text lives until the call returns.
        unsafe { SetFileAttributesW(&name, FILE_ATTRIBUTE_OFFLINE) }.unwrap();
        let open = |_: &Path| -> Result<Pretended> { unreachable!("would download it") };
        let nothing = read(std::slice::from_ref(&file), &CancelToken::new(), &open).unwrap();
        assert!(nothing.details.is_empty());
        let refused = change_with(&file, &[title("a")], &open).unwrap_err();
        assert_eq!(refused.code, ErrorCode::OnlyInCloud);
        assert_eq!(refused.path.as_deref(), file.to_str());
    }

    /// Wine has no handler that writes.
    #[test]
    fn details_of_a_picture_can_be_changed() {
        if !windows_only("details of a picture") {
            return;
        }
        let folder = Folder::new("details");
        let file = folder.file("照片.jpg", include_bytes!("testing/pixel.jpg"));
        let text = folder.file("a.txt", b"text");
        let details = vec![
            title("标题"),
            FileDetail::Subject("主题".into()),
            FileDetail::Authors(list(&["王 晓", "Ann"])),
            FileDetail::Keywords(list(&["海", "日落"])),
            FileDetail::Comments("说明".into()),
            FileDetail::Copyright("©".into()),
            FileDetail::Rating(4),
        ];
        let change = |path: &Path, details: &[FileDetail]| change_with(path, details, &Store::open);
        let read = |paths: &[PathBuf]| read(paths, &CancelToken::new(), &Store::open);
        change(&file, &details).unwrap();
        let stored = read(std::slice::from_ref(&file)).unwrap().details;
        assert_eq!(stored.len(), details.len(), "{stored:?}");
        for (stored, wanted) in stored.iter().zip(&details) {
            assert!(same(stored, wanted), "{stored:?} {wanted:?}");
        }
        // One field alone; the others stay.
        change(&file, &[title("")]).unwrap();
        let stored = read(std::slice::from_ref(&file)).unwrap().details;
        assert_eq!(stored[0], title(""));
        assert!(same(&stored[2], &details[2]));

        let refused = change(&text, &[title("a")]).unwrap_err();
        assert_eq!(refused.code, ErrorCode::Unsupported);
        assert_eq!(std::fs::read(&text).unwrap(), b"text");
        assert!(read(&[file, text]).unwrap().details.is_empty());
        assert_eq!(std::fs::read_dir(folder.path()).unwrap().count(), 2);
    }
}
