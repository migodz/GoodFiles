//! Nothing here touches a file outside of a temporary folder.

mod cleaning;
mod following;

use super::*;
use crate::edit::disk::{Step, fail_at, run_at};
use crate::edit::isolated;
use gf_contracts::media::{Adjustments, EditedImage};
use std::fs::{File, FileTimes};
use std::io;
use std::process::Command;
use std::time::SystemTime;

const STEPS: [Step; 8] = [
    Step::KeepOriginal,
    Step::FlushOriginal,
    Step::Record,
    Step::Write,
    Step::Flush,
    Step::Check,
    Step::Exchange,
    Step::Finish,
];

/// Works in this process instead of a separate one.
pub struct Direct;

impl Painter for Direct {
    fn look(&self, file: &Path, _: &CancelToken) -> Result<Looked, ErrorInfo> {
        prepare();
        isolated::look(file, &|| {})
    }

    fn make(&self, wanted: &Wanted, _: &CancelToken) -> Result<(Made, Vec<u8>), ErrorInfo> {
        prepare();
        isolated::make(wanted, &|| {})
    }
}

/// COM, which the separate process has on every thread.
fn prepare() {
    #[cfg(windows)]
    // SAFETY: A thread may ask for the same more than once.
    let _ = unsafe {
        use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx};
        CoInitializeEx(None, COINIT_MULTITHREADED)
    };
}

fn sample(name: &str) -> Vec<u8> {
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests");
    let own = folder.join("edits").join(name);
    std::fs::read(own)
        .or_else(|_| std::fs::read(folder.join("pictures").join(name)))
        .unwrap()
}

/// A photo that differs from others by what follows its end.
fn photo(tag: &str) -> Vec<u8> {
    [&sample("turned.jpg")[..], tag.as_bytes()].concat()
}

struct Scratch {
    folder: PathBuf,
    saver: Saver<Direct>,
    /// Another process looks at it.
    stays: bool,
}

impl Scratch {
    fn new(name: &str) -> Self {
        let name = format!("gf-save-{}-{name}", std::process::id());
        let folder = std::env::temp_dir().join(name);
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(folder.join("photos")).unwrap();
        Self::at(folder)
    }

    fn at(folder: PathBuf) -> Self {
        let originals = Arc::new(Originals::new(folder.join("originals")));
        Self {
            folder,
            saver: Saver::new(originals, Direct),
            stays: false,
        }
    }

    /// As after the application was started again.
    fn again(mut self) -> Self {
        self.stays = true;
        let folder = self.folder.clone();
        self.saver.originals.close();
        drop(self);
        Self::at(folder)
    }

    fn path(&self, name: &str) -> PathBuf {
        self.folder.join("photos").join(name)
    }

    /// Changed at a fixed time that is long ago.
    fn write(&self, name: &str, contents: &[u8]) -> PathBuf {
        let path = self.path(name);
        std::fs::write(&path, contents).unwrap();
        let file = File::options().write(true).open(&path).unwrap();
        let time = FileTimes::new().set_modified(long_ago());
        file.set_times(time).unwrap();
        path
    }

    fn names(&self) -> Vec<String> {
        let all = std::fs::read_dir(self.folder.join("photos")).unwrap();
        let name = |entry: io::Result<std::fs::DirEntry>| entry.unwrap().file_name();
        let mut names: Vec<_> = all
            .map(|entry| name(entry).into_string().unwrap())
            .collect();
        names.sort();
        names
    }

    fn save(&self, path: &Path, work: &Work) -> Result<Saved, ErrorInfo> {
        self.saver.save(path, work, &CancelToken::new())
    }

    fn edit(&self, path: &Path, edit: ImageEdit) -> Result<Saved, ErrorInfo> {
        self.save(path, &replacing(edit))
    }

    fn turn(&self, path: &Path) -> Result<Saved, ErrorInfo> {
        self.save(path, &turning())
    }

    fn undo(&self, saved: &Saved) -> Result<Saved, ErrorInfo> {
        let replaced = saved.replaced.clone().unwrap();
        self.save(&replaced.path.clone(), &Work::Undo(replaced))
    }

    fn restore(&self, path: &Path) -> Result<Saved, ErrorInfo> {
        self.save(
            path,
            &Work::Restore {
                as_copy: false,
                version: None,
            },
        )
    }

    fn edited(&self, path: &Path) -> Option<EditedImage> {
        let kept = self.saver.originals.of_file(path, &CancelToken::new());
        kept.unwrap().map(|kept| kept.described())
    }

    fn edit_of(&self, path: &Path) -> Option<ImageEdit> {
        self.edited(path)?.edit
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        self.saver.originals.close();
        if !self.stays {
            let _ = std::fs::remove_dir_all(&self.folder);
        }
    }
}

fn long_ago() -> SystemTime {
    SystemTime::UNIX_EPOCH + Duration::from_secs(1_500_000_000)
}

fn modified(path: &Path) -> SystemTime {
    std::fs::metadata(path).unwrap().modified().unwrap()
}

fn replacing(edit: ImageEdit) -> Work {
    Work::Apply {
        change: EditChange::Replace { edit },
        mode: SaveMode::Replace,
        version: None,
    }
}

fn turning() -> Work {
    Work::Apply {
        change: EditChange::Turn {
            quarter_turns: 1,
            flip_horizontal: false,
            flip_vertical: false,
        },
        mode: SaveMode::Replace,
        version: None,
    }
}

fn copying(edit: ImageEdit, format: Option<ImageFormat>) -> Work {
    Work::Apply {
        change: EditChange::Replace { edit },
        mode: SaveMode::Copy { format },
        version: None,
    }
}

fn turned(quarter_turns: u8) -> ImageEdit {
    ImageEdit {
        quarter_turns,
        ..ImageEdit::default()
    }
}

fn brighter() -> ImageEdit {
    ImageEdit {
        adjust: Adjustments {
            exposure: 0.5,
            ..Adjustments::default()
        },
        ..ImageEdit::default()
    }
}

/// What the edit makes of these contents.
fn made(scratch: &Scratch, contents: &[u8], edit: ImageEdit, format: ImageFormat) -> Vec<u8> {
    let path = scratch.folder.join("expected");
    std::fs::write(&path, contents).unwrap();
    let wanted = Wanted {
        file: path.as_path().into(),
        edit,
        format,
        quality: QUALITY,
        keep_metadata: true,
    };
    Direct.make(&wanted, &CancelToken::new()).unwrap().1
}

fn code<T: std::fmt::Debug>(result: Result<T, ErrorInfo>) -> ErrorCode {
    result.unwrap_err().code
}

#[test]
fn a_file_is_replaced_and_restored_exactly() {
    let scratch = Scratch::new("restored");
    let original = photo("one");
    let path = scratch.write("a.jpg", &original);
    assert!(scratch.edited(&path).is_none());
    assert!(!scratch.folder.join("originals").exists());

    let saved = scratch.edit(&path, turned(1)).unwrap();
    assert_eq!(saved.paths, std::slice::from_ref(&path));
    let new = std::fs::read(&path).unwrap();
    assert_eq!(new, made(&scratch, &original, turned(1), ImageFormat::Jpeg));
    let edited = scratch.edited(&path).unwrap();
    assert_eq!((edited.width, edited.height), (200, 300));
    assert_eq!(edited.edit, Some(turned(1)));
    assert!(modified(&path) > long_ago());

    // Also by another run of the application.
    let scratch = scratch.again();
    assert_eq!(scratch.edit_of(&path), Some(turned(1)));
    scratch.restore(&path).unwrap();
    assert_eq!(std::fs::read(&path).unwrap(), original);
    assert_eq!(modified(&path), long_ago());
    assert!(scratch.edited(&path).is_none());
    // There is nothing more to restore, which is no failure.
    assert!(scratch.restore(&path).unwrap().paths.is_empty());
    assert_eq!(scratch.names(), ["a.jpg"]);
}

#[test]
fn every_edit_starts_from_the_original() {
    let scratch = Scratch::new("again");
    let original = photo("one");
    let path = scratch.write("a.jpg", &original);
    for quarter_turns in [1, 2, 3] {
        assert!(scratch.turn(&path).unwrap().paths.len() == 1);
        let expected = made(
            &scratch,
            &original,
            turned(quarter_turns),
            ImageFormat::Jpeg,
        );
        assert_eq!(std::fs::read(&path).unwrap(), expected);
        assert_eq!(scratch.edit_of(&path), Some(turned(quarter_turns)));
    }
    // The fourth turn is the picture as it was, and not a new one that looks the same.
    scratch.turn(&path).unwrap();
    assert_eq!(std::fs::read(&path).unwrap(), original);
    assert!(scratch.edited(&path).is_none());
    // The same edit again changes nothing.
    scratch.edit(&path, brighter()).unwrap();
    let once = modified(&path);
    assert!(scratch.edit(&path, brighter()).unwrap().paths.is_empty());
    assert_eq!(modified(&path), once);
    // One original for all of them.
    let kept = std::fs::read_dir(scratch.folder.join("originals")).unwrap();
    let pictures = kept.filter(|one| {
        let name = one.as_ref().unwrap().file_name().into_string().unwrap();
        name.ends_with(".jpg")
    });
    assert_eq!(pictures.count(), 1);
}

#[test]
fn undoing_gives_back_the_same_bytes_and_repeats_too() {
    let scratch = Scratch::new("undone");
    let original = photo("one");
    let path = scratch.write("a.jpg", &original);
    let contents = || std::fs::read(&path).unwrap();
    let first = scratch.edit(&path, turned(1)).unwrap();
    let (one, one_modified) = (contents(), modified(&path));
    let second = scratch.edit(&path, brighter()).unwrap();
    let two = contents();
    // The first can only be undone after the second.
    assert_eq!(code(scratch.undo(&first)), ErrorCode::Changed);
    assert_eq!(contents(), two);

    let undone = scratch.undo(&second).unwrap();
    assert_eq!((contents(), modified(&path)), (one.clone(), one_modified));
    assert_eq!(scratch.edit_of(&path), Some(turned(1)));
    let redone = scratch.undo(&undone).unwrap();
    assert_eq!(contents(), two);
    assert_eq!(scratch.edit_of(&path), Some(brighter()));
    scratch.undo(&redone).unwrap();
    let undone = scratch.undo(&first).unwrap();
    assert_eq!((contents(), modified(&path)), (original, long_ago()));
    assert!(scratch.edited(&path).is_none());
    scratch.undo(&undone).unwrap();
    assert_eq!(contents(), one);

    // Restoring can be undone as well.
    let restored = scratch.restore(&path).unwrap();
    scratch.undo(&restored).unwrap();
    assert_eq!(contents(), one);
    assert_eq!(scratch.edit_of(&path), Some(turned(1)));
    // Somebody else has changed the file since.
    std::fs::write(&path, photo("other")).unwrap();
    assert_eq!(code(scratch.undo(&first)), ErrorCode::Changed);
    assert_eq!(contents(), photo("other"));
}

#[test]
fn what_another_program_wrote_is_kept_as_well() {
    let scratch = Scratch::new("others");
    let (one, two) = (photo("one"), photo("two"));
    let path = scratch.write("a.jpg", &one);
    scratch.edit(&path, turned(1)).unwrap();
    // Into the same file.
    std::fs::write(&path, &two).unwrap();
    let edited = scratch.edited(&path).unwrap();
    assert_eq!(edited.edit, None);
    assert_eq!(code(scratch.restore(&path)), ErrorCode::Changed);
    assert_eq!(std::fs::read(&path).unwrap(), two);

    // The next edit starts from there.
    scratch.edit(&path, brighter()).unwrap();
    assert_eq!(scratch.edit_of(&path), Some(brighter()));
    let new = std::fs::read(&path).unwrap();
    assert_eq!(new, made(&scratch, &two, brighter(), ImageFormat::Jpeg));
    let copies = Work::Restore {
        as_copy: true,
        version: None,
    };
    let saved = scratch.save(&path, &copies).unwrap();
    let written = ["a (2).jpg", "a (3).jpg"].map(|name| scratch.path(name));
    assert_eq!(saved.paths, written);
    let names = ["a (2).jpg", "a (3).jpg", "a.jpg"];
    assert_eq!(scratch.names(), names);
    assert_eq!(std::fs::read(scratch.path(names[0])).unwrap(), two);
    assert_eq!(std::fs::read(scratch.path(names[1])).unwrap(), one);
    assert_eq!(modified(&scratch.path(names[1])), long_ago());
    assert_eq!(std::fs::read(&path).unwrap(), new);

    // One copy is there when the next one fails.
    let mut copied = 0;
    let full = move || {
        copied += 1;
        let ok = copied == 1;
        ok.then_some(()).ok_or(io::ErrorKind::StorageFull.into())
    };
    let some = run_at(Step::Write, full, || scratch.save(&path, &copies)).unwrap();
    assert_eq!(some.paths, [scratch.path("a (4).jpg")]);
    assert_eq!(
        some.error.map(|error| error.code),
        Some(ErrorCode::DiskFull)
    );

    // Restoring brings back the original before.
    scratch.restore(&path).unwrap();
    assert_eq!(std::fs::read(&path).unwrap(), two);
    assert_eq!(scratch.edited(&path).unwrap().edit, None);
    assert_eq!(code(scratch.restore(&path)), ErrorCode::Changed);
}

#[test]
fn an_original_belongs_to_the_contents_and_not_to_the_name() {
    let scratch = Scratch::new("moved");
    let path = scratch.write("a.jpg", &photo("one"));
    scratch.edit(&path, turned(1)).unwrap();
    let (moved, copied) = (scratch.path("b.jpg"), scratch.path("c.jpg"));
    std::fs::rename(&path, &moved).unwrap();
    std::fs::copy(&moved, &copied).unwrap();
    // Another file in the old place may be the same one, saved by another program.
    scratch.write("a.jpg", &photo("two"));
    assert_eq!(scratch.edited(&path).unwrap().edit, None);
    for path in [&moved, &copied] {
        assert_eq!(scratch.edit_of(path), Some(turned(1)));
        scratch.restore(path).unwrap();
        assert_eq!(std::fs::read(path).unwrap(), photo("one"));
        assert!(scratch.edited(path).is_none());
    }
    // One of two files with the same contents changes; the other keeps its line.
    for name in ["d.jpg", "e.jpg"] {
        let path = scratch.write(name, &photo("same"));
        scratch.edit(&path, turned(1)).unwrap();
    }
    std::fs::write(scratch.path("d.jpg"), photo("other")).unwrap();
    assert_eq!(scratch.edited(&scratch.path("d.jpg")).unwrap().edit, None);
    assert_eq!(scratch.edit_of(&scratch.path("e.jpg")), Some(turned(1)));
}

/// The ways in which a file is replaced, with the file as it is before.
fn ways(scratch: &Scratch, tag: &str) -> Vec<(PathBuf, Work, Vec<u8>)> {
    let path = |name: &str| scratch.write(name, &photo(&format!("{tag} {name}")));
    let fresh = path("fresh.jpg");
    let edited = path("edited.jpg");
    scratch.edit(&edited, turned(2)).unwrap();
    let restored = path("restored.jpg");
    scratch.edit(&restored, turned(2)).unwrap();
    let undone = path("undone.jpg");
    let saved = scratch.edit(&undone, turned(2)).unwrap();
    let others = path("others.jpg");
    scratch.edit(&others, turned(2)).unwrap();
    std::fs::write(&others, photo(&format!("{tag} changed"))).unwrap();
    let all = [
        (fresh, turning()),
        (edited, turning()),
        (
            restored,
            Work::Restore {
                as_copy: false,
                version: None,
            },
        ),
        (undone, Work::Undo(saved.replaced.unwrap())),
        (others, turning()),
    ];
    let with_contents = |(path, work): (PathBuf, Work)| {
        let contents = std::fs::read(&path).unwrap();
        (path, work, contents)
    };
    all.into_iter().map(with_contents).collect()
}

#[test]
fn a_failure_at_any_step_leaves_the_file_as_it_was() {
    let scratch = Scratch::new("faults");
    let kinds = [
        (io::ErrorKind::StorageFull, ErrorCode::DiskFull),
        (io::ErrorKind::PermissionDenied, ErrorCode::AccessDenied),
        (io::ErrorKind::ResourceBusy, ErrorCode::InUse),
    ];
    for (number, step) in STEPS.into_iter().enumerate() {
        let (kind, expected) = kinds[number % kinds.len()];
        for (path, work, before) in ways(&scratch, &format!("{step:?}")) {
            let edited = scratch.edited(&path);
            let time = modified(&path);
            let result = fail_at(step, kind, || scratch.save(&path, &work));
            let name = path.file_name().unwrap().to_owned();
            // Not every way has every step, and after the last one the file is saved.
            if let Err(error) = result {
                assert_eq!(error.code, expected, "{step:?} {name:?}");
                assert_ne!(step, Step::Finish);
                assert_eq!(std::fs::read(&path).unwrap(), before, "{step:?} {name:?}");
                assert_eq!(modified(&path), time);
                let now = scratch.edited(&path);
                let edit = |one: Option<EditedImage>| one.map(|one| one.edit);
                assert_eq!(edit(now), edit(edited), "{step:?} {name:?}");
                // Afterwards the same works.
                scratch.save(&path, &work).unwrap();
            } else {
                let first = [Step::KeepOriginal, Step::FlushOriginal];
                assert!(step == Step::Finish || first.contains(&step), "{step:?}");
            }
            let after = std::fs::read(&path).unwrap();
            assert_ne!(after, before);
            // Whatever is in the file now, the original of it is known.
            if name != "restored.jpg" && name != "undone.jpg" {
                assert!(scratch.edit_of(&path).is_some(), "{step:?} {name:?}");
            }
        }
        let names = scratch.names();
        assert_eq!(names.len(), 5, "{names:?}");
    }
}

/// Starts itself for every step, and ends there without cleaning up.
#[test]
fn a_crash_at_any_step_leaves_the_old_file_or_the_new_one() {
    const NAME: &str = "edit::save::tests::a_crash_at_any_step_leaves_the_old_file_or_the_new_one";
    if let Some(folder) = std::env::var_os("GF_TEST_FOLDER") {
        let mut scratch = Scratch::at(folder.into());
        scratch.stays = true;
        let name = std::env::var("GF_TEST_FILE").unwrap();
        let _ = scratch.turn(&scratch.path(&name));
        return;
    }
    let mut scratch = Scratch::new("crash");
    for step in STEPS {
        for (path, _, before) in ways(&scratch, &format!("{step:?}")) {
            let name = path.file_name().unwrap().to_owned();
            let edit = scratch.edit_of(&path);
            // Two of them would do the same as others.
            if name == "restored.jpg" || name == "undone.jpg" {
                std::fs::remove_file(&path).unwrap();
                continue;
            }
            scratch = scratch.again();
            let mut test = Command::new(std::env::current_exe().unwrap());
            test.args([NAME, "--exact"]);
            test.env("GF_TEST_FOLDER", &scratch.folder);
            test.env("GF_TEST_FILE", &name);
            test.env("GF_TEST_STOP_AT", format!("{step:?}"));
            let ended = test.output().unwrap();
            assert!(!ended.status.success(), "{step:?} {name:?}");

            scratch.saver.originals.recover();
            let after = std::fs::read(&path).unwrap();
            let now = scratch.edit_of(&path);
            if after == before {
                assert_eq!(now, edit, "{step:?} {name:?}");
                assert_ne!(step, Step::Finish);
            } else {
                assert_eq!(step, Step::Finish);
                assert!(now.is_some());
                scratch.restore(&path).unwrap();
            }
        }
        let names = scratch.names();
        assert_eq!(names, ["edited.jpg", "fresh.jpg", "others.jpg"], "{step:?}");
        let left = std::fs::read_dir(scratch.folder.join("originals")).unwrap();
        let mut left = left.map(|one| one.unwrap().file_name().into_string().unwrap());
        assert!(!left.any(|name| name.starts_with("part-")));
    }
}

#[test]
fn a_file_that_the_system_had_moved_away_is_put_back() {
    let scratch = Scratch::new("away");
    let path = scratch.write("a.jpg", &photo("one"));
    let begin = |path: &Path| {
        let beside = Beside::new(path).unwrap();
        let plan = Plan {
            path,
            beside: &beside,
            before: Contents::of(&photo("one")),
            after: Contents::of(b"new"),
            made: None,
        };
        scratch.saver.originals.begin(plan).unwrap();
        beside
    };
    // `ReplaceFileW` was interrupted between its two steps.
    let beside = begin(&path);
    std::fs::rename(&path, &beside.backup).unwrap();
    std::fs::write(&beside.temporary, b"new").unwrap();
    // The folder of this one is on a drive that is not connected.
    let far = scratch.path("drive").join("b.jpg");
    std::fs::create_dir(far.parent().unwrap()).unwrap();
    std::fs::write(&far, photo("two")).unwrap();
    let far_beside = begin(&far);
    std::fs::rename(&far, &far_beside.backup).unwrap();
    let gone = scratch.folder.join("gone");
    std::fs::rename(far.parent().unwrap(), &gone).unwrap();

    let scratch = scratch.again();
    scratch.saver.originals.recover();
    assert_eq!(std::fs::read(&path).unwrap(), photo("one"));
    assert_eq!(scratch.names(), ["a.jpg"]);
    // It is put in order when the drive is there again.
    std::fs::rename(&gone, far.parent().unwrap()).unwrap();
    let scratch = scratch.again();
    scratch.saver.originals.recover();
    assert_eq!(std::fs::read(&far).unwrap(), photo("two"));
    assert!(!far_beside.backup.exists());
}

#[test]
fn recovering_leaves_alone_what_this_run_has_begun() {
    let scratch = Scratch::new("just begun");
    let path = scratch.write("a.jpg", &photo("one"));
    let originals = &scratch.saver.originals;
    let beside = Beside::new(&path).unwrap();
    let copy = Beside::new(&path).unwrap();
    let plan = Plan {
        path: &path,
        beside: &beside,
        before: Contents::of(&photo("one")),
        after: Contents::of(b"new"),
        made: None,
    };
    originals.begin(plan).unwrap();
    originals.begin_copy(&path, &copy).unwrap();
    for beside in [&beside, &copy] {
        std::fs::write(&beside.temporary, b"new").unwrap();
    }
    originals.recover();
    assert!(beside.temporary.exists() && copy.temporary.exists());
    let scratch = scratch.again();
    scratch.saver.originals.recover();
    assert_eq!(scratch.names(), ["a.jpg"]);
}

#[test]
fn a_file_that_changes_while_it_is_saved_is_left_alone() {
    let scratch = Scratch::new("changing");
    for (step, name) in [
        (Step::FlushOriginal, "first.jpg"),
        (Step::Write, "write.jpg"),
        (Step::Check, "check.jpg"),
    ] {
        let path = scratch.write(name, &photo("one"));
        // Written to on systems that let others write, and otherwise replaced.
        let other = scratch.folder.join("other");
        std::fs::write(&other, photo("other")).unwrap();
        let (from, to) = (other.clone(), path.clone());
        let change = move || match cfg!(windows) {
            true => std::fs::rename(&from, &to),
            false => std::fs::write(&to, photo("other")),
        };
        let mut before = Some(());
        let once = move || before.take().map_or(Ok(()), |()| change());
        let result = run_at(step, once, || scratch.turn(&path));
        if cfg!(windows) && std::fs::read(&path).unwrap() == photo("one") {
            // Windows did not allow it.
            continue;
        }
        assert_eq!(code(result), ErrorCode::Changed, "{name}");
        assert_eq!(std::fs::read(&path).unwrap(), photo("other"));
        assert!(scratch.edited(&path).is_none());
    }
    assert_eq!(scratch.names().len(), 3);
    // Changed since the user saw it.
    let path = scratch.path("first.jpg");
    let version = location::look(&path, &|| {}).unwrap().stamp();
    let work = |version: &str| Work::Apply {
        change: EditChange::Replace { edit: turned(1) },
        mode: SaveMode::Replace,
        version: Some(version.into()),
    };
    std::fs::write(&path, photo("another")).unwrap();
    assert_eq!(
        code(scratch.save(&path, &work(&version))),
        ErrorCode::Changed
    );
    assert_eq!(std::fs::read(&path).unwrap(), photo("another"));
    let version = location::look(&path, &|| {}).unwrap().stamp();
    scratch.save(&path, &work(&version)).unwrap();
}

#[test]
fn many_changes_of_one_file_at_the_same_time_all_count() {
    let scratch = Scratch::new("together");
    let path = scratch.write("a.jpg", &photo("one"));
    std::thread::scope(|scope| {
        for _ in 0..7 {
            scope.spawn(|| scratch.turn(&path).unwrap());
        }
    });
    assert_eq!(scratch.edit_of(&path), Some(turned(3)));
    // Copies with the same contents at the same time.
    let paths: Vec<_> = (0..6)
        .map(|n| scratch.write(&format!("{n}.jpg"), &photo("same")))
        .collect();
    std::thread::scope(|scope| {
        for path in &paths {
            scope.spawn(|| scratch.turn(path).unwrap());
        }
    });
    for path in &paths {
        scratch.restore(path).unwrap();
        assert_eq!(std::fs::read(path).unwrap(), photo("same"));
    }
    assert_eq!(scratch.names().len(), 7);
}

#[test]
fn without_a_usable_database_nothing_is_changed() {
    let scratch = Scratch::new("locked");
    let path = scratch.write("a.jpg", &photo("one"));
    scratch.turn(&path).unwrap();
    let before = std::fs::read(&path).unwrap();
    let database = scratch.folder.join("originals").join("originals.db");
    let other = rusqlite::Connection::open(&database).unwrap();
    other.execute_batch("BEGIN IMMEDIATE").unwrap();
    assert_eq!(code(scratch.turn(&path)), ErrorCode::InUse);
    assert_eq!(std::fs::read(&path).unwrap(), before);
    assert_eq!(scratch.names(), ["a.jpg"]);
    other.execute_batch("ROLLBACK").unwrap();
    // Made by a version that does not exist yet.
    other.pragma_update(None, "user_version", 2).unwrap();
    drop(other);
    let scratch = scratch.again();
    assert_eq!(code(scratch.turn(&path)), ErrorCode::AccessDenied);
    assert_eq!(std::fs::read(&path).unwrap(), before);
    let other = rusqlite::Connection::open(&database).unwrap();
    let kept: u32 = other
        .query_row("SELECT count(*) FROM originals", [], |row| row.get(0))
        .unwrap();
    assert_eq!(kept, 1);
}

#[test]
fn a_damaged_database_is_replaced_by_the_backup() {
    let scratch = Scratch::new("damaged");
    let path = scratch.write("a.jpg", &photo("one"));
    scratch.turn(&path).unwrap();
    let database = scratch.folder.join("originals").join("originals.db");
    let damage = |scratch: Scratch| {
        let scratch = scratch.again();
        std::fs::write(&database, vec![7; 40_000]).unwrap();
        scratch
    };
    let scratch = damage(scratch);
    assert_eq!(scratch.edit_of(&path), Some(turned(1)));
    scratch.turn(&path).unwrap();
    assert_eq!(scratch.edit_of(&path), Some(turned(2)));
    // The damaged one stays for whoever can read it.
    let all = |scratch: &Scratch| {
        let folder = std::fs::read_dir(scratch.folder.join("originals")).unwrap();
        let names = folder.map(|one| one.unwrap().file_name().into_string().unwrap());
        names.collect::<Vec<_>>()
    };
    let damaged = |name: &&String| name.starts_with("originals.damaged-");
    assert_eq!(all(&scratch).iter().filter(damaged).count(), 1);

    // Without a backup the file is one like any other, and the originals are still there.
    let scratch = damage(scratch);
    std::fs::remove_file(database.with_file_name("originals.backup.db")).unwrap();
    let before = std::fs::read(&path).unwrap();
    assert!(scratch.edited(&path).is_none());
    scratch.turn(&path).unwrap();
    scratch.restore(&path).unwrap();
    assert_eq!(std::fs::read(&path).unwrap(), before);
    let pictures = all(&scratch)
        .iter()
        .filter(|name| name.ends_with(".jpg"))
        .count();
    assert_eq!(pictures, 2);
}

#[test]
fn a_lost_original_does_not_count() {
    let scratch = Scratch::new("lost");
    let path = scratch.write("a.jpg", &photo("one"));
    let saved = scratch.turn(&path).unwrap();
    let before = std::fs::read(&path).unwrap();
    let kept = scratch.saver.originals.of_file(&path, &CancelToken::new());
    let kept = kept.unwrap().unwrap().file;
    // Damaged without a change of its length: noticed when it is written back.
    let mut broken = std::fs::read(&kept).unwrap();
    broken[1000] ^= 1;
    std::fs::write(&kept, &broken).unwrap();
    assert_eq!(code(scratch.restore(&path)), ErrorCode::Corrupt);
    assert_eq!(code(scratch.turn(&path)), ErrorCode::Corrupt);
    assert_eq!(code(scratch.undo(&saved)), ErrorCode::Corrupt);
    assert_eq!(std::fs::read(&path).unwrap(), before);
    // It is not taken for the original of another file with the same contents either.
    let other = scratch.write("b.jpg", &photo("one"));
    scratch.turn(&other).unwrap();
    std::fs::remove_file(&kept).unwrap();
    scratch.restore(&other).unwrap();
    assert_eq!(std::fs::read(&other).unwrap(), photo("one"));

    let scratch = scratch.again();
    let path = scratch.write("c.jpg", &sample("photo.jpg"));
    scratch.turn(&path).unwrap();
    let before = std::fs::read(&path).unwrap();
    let kept = scratch.saver.originals.of_file(&path, &CancelToken::new());
    std::fs::remove_file(kept.unwrap().unwrap().file).unwrap();
    let scratch = scratch.again();
    assert!(scratch.edited(&path).is_none());
    // What is there now is the best that there is, and it is kept.
    scratch.turn(&path).unwrap();
    scratch.restore(&path).unwrap();
    assert_eq!(std::fs::read(&path).unwrap(), before);
    assert_eq!(scratch.names(), ["a.jpg", "b.jpg", "c.jpg"]);
}

#[test]
fn copies_never_replace_anything() {
    let scratch = Scratch::new("copies");
    let original = photo("one");
    let path = scratch.write("a.jpg", &original);
    scratch.write("a (2).jpg", b"mine");
    let saved = scratch.save(&path, &copying(brighter(), None)).unwrap();
    assert_eq!(saved.paths, [scratch.path("a (3).jpg")]);
    assert!(saved.replaced.is_none());
    assert_eq!(std::fs::read(&path).unwrap(), original);
    assert_eq!(modified(&path), long_ago());
    assert!(scratch.edited(&path).is_none());
    // A name that was free a moment ago.
    let taken = scratch.path("a (4).jpg");
    let take = move || match taken.exists() {
        true => Ok(()),
        false => std::fs::write(&taken, b"mine"),
    };
    let work = copying(brighter(), None);
    let saved = run_at(Step::Place, take, || scratch.save(&path, &work));
    assert_eq!(saved.unwrap().paths, [scratch.path("a (5).jpg")]);
    for name in ["a (2).jpg", "a (4).jpg"] {
        assert_eq!(std::fs::read(scratch.path(name)).unwrap(), b"mine");
    }

    // Without an edit it is the same file again.
    let same = scratch.save(&path, &copying(ImageEdit::default(), None));
    let same = same.unwrap().paths.remove(0);
    assert_eq!(std::fs::read(&same).unwrap(), original);
    // From the original, with the edit that the file has.
    scratch.turn(&path).unwrap();
    let convert = |format| Work::Convert {
        format,
        quality: QUALITY,
        keep_metadata: true,
    };
    let png = scratch.save(&path, &convert(ImageFormat::Png)).unwrap();
    assert_eq!(png.paths, [scratch.path("a.png")]);
    let expected = made(&scratch, &original, turned(1), ImageFormat::Png);
    assert_eq!(std::fs::read(scratch.path("a.png")).unwrap(), expected);

    // Every step may fail, and nothing is left.
    let before = scratch.names();
    for step in [Step::Write, Step::Flush, Step::Place] {
        let result = fail_at(step, io::ErrorKind::StorageFull, || {
            scratch.save(&path, &convert(ImageFormat::Tiff))
        });
        assert_eq!(code(result), ErrorCode::DiskFull);
        assert_eq!(scratch.names(), before);
    }
}

#[test]
fn files_that_cannot_be_replaced_say_why() {
    let scratch = Scratch::new("refused");
    let pages = scratch.write("pages.tif", &sample("pages.tif"));
    assert_eq!(code(scratch.turn(&pages)), ErrorCode::Unsupported);
    let text = scratch.write("text.jpg", b"not a picture");
    assert!(scratch.turn(&text).is_err());
    let missing = scratch.path("missing.jpg");
    assert_eq!(code(scratch.turn(&missing)), ErrorCode::NotFound);
    assert!(scratch.turn(&scratch.folder.join("photos")).is_err());

    let path = scratch.write("a.jpg", &photo("one"));
    let protect = |readonly| {
        let mut rights = std::fs::metadata(&path).unwrap().permissions();
        rights.set_readonly(readonly);
        std::fs::set_permissions(&path, rights).unwrap();
    };
    protect(true);
    assert_eq!(code(scratch.turn(&path)), ErrorCode::ReadOnly);
    // A copy needs no permission to change the file.
    scratch.save(&path, &copying(turned(1), None)).unwrap();
    protect(false);
    let cancelled = CancelToken::new();
    cancelled.cancel();
    let result = scratch.saver.save(&path, &turning(), &cancelled);
    assert_eq!(code(result), ErrorCode::Cancelled);
    assert_eq!(std::fs::read(&path).unwrap(), photo("one"));
    // A picture would be larger than any that can be saved.
    let large = ImageEdit {
        output_width: Some(32_768),
        output_height: Some(32_768),
        ..ImageEdit::default()
    };
    assert_eq!(code(scratch.edit(&path, large)), ErrorCode::TooLarge);
    assert_eq!(
        scratch.names(),
        ["a (2).jpg", "a.jpg", "pages.tif", "text.jpg"]
    );
}

#[cfg(unix)]
#[test]
fn a_link_stays_a_link_and_rights_stay() {
    use std::os::unix::fs::{PermissionsExt, symlink};
    let scratch = Scratch::new("links");
    let target = scratch.folder.join("target.jpg");
    std::fs::write(&target, photo("one")).unwrap();
    let mode = std::fs::Permissions::from_mode(0o640);
    std::fs::set_permissions(&target, mode).unwrap();
    let link = scratch.path("link.jpg");
    symlink(&target, &link).unwrap();
    let saved = scratch.turn(&link).unwrap();
    assert_eq!(saved.paths, std::slice::from_ref(&link));
    assert!(std::fs::symlink_metadata(&link).unwrap().is_symlink());
    assert_ne!(std::fs::read(&target).unwrap(), photo("one"));
    let mode = std::fs::metadata(&target).unwrap().permissions().mode();
    assert_eq!(mode & 0o777, 0o640);
    // Both names lead to the same original, also after another program changed the file.
    assert_eq!(scratch.edit_of(&target), Some(turned(1)));
    let contents = std::fs::read(&target).unwrap();
    std::fs::write(&target, photo("two")).unwrap();
    assert_eq!(scratch.edited(&link).unwrap().edit, None);
    std::fs::write(&target, contents).unwrap();
    scratch.undo(&saved).unwrap();
    assert_eq!(std::fs::read(&target).unwrap(), photo("one"));
    // A copy goes to where the user sees the file.
    let copy = scratch.save(&link, &copying(turned(1), None)).unwrap();
    assert_eq!(copy.paths, [scratch.path("link (2).jpg")]);
}

#[cfg(windows)]
mod on_windows {
    use super::*;
    use std::os::windows::fs::{MetadataExt, OpenOptionsExt};

    fn rights(path: &Path) -> String {
        let shown = Command::new("icacls").arg(path).output().unwrap();
        String::from_utf8_lossy(&shown.stdout).into_owned()
    }

    #[test]
    fn what_belongs_to_the_file_stays() {
        let scratch = Scratch::new("belongings");
        let path = scratch.write("a.jpg", &photo("one"));
        let created = SystemTime::UNIX_EPOCH + Duration::from_secs(1_400_000_000);
        {
            use std::os::windows::fs::FileTimesExt;
            let file = File::options().write(true).open(&path).unwrap();
            file.set_times(FileTimes::new().set_created(created))
                .unwrap();
        }
        let stream = |path: &Path| PathBuf::from(format!("{}:note", path.display()));
        std::fs::write(stream(&path), "from the internet").unwrap();
        for arguments in [["/inheritance:d", "/q"], ["/grant", "*S-1-5-32-546:(R)"]] {
            let done = Command::new("icacls").arg(&path).args(arguments).output();
            assert!(done.unwrap().status.success());
        }
        let hidden = Command::new("attrib").arg("+h").arg(&path).status();
        assert!(hidden.unwrap().success());
        let before = rights(&path);
        let modified = || std::fs::metadata(&path).unwrap().modified().unwrap();
        let first = modified();
        let check = |what: &str| {
            let metadata = std::fs::metadata(&path).unwrap();
            assert_eq!(metadata.created().unwrap(), created, "{what}");
            assert_eq!(metadata.file_attributes() & 2, 2, "{what}");
            assert_eq!(rights(&path), before, "{what}");
            let note = std::fs::read_to_string(stream(&path)).unwrap();
            assert_eq!(note, "from the internet", "{what}");
        };
        let saved = scratch.turn(&path).unwrap();
        check("saved");
        scratch.undo(&saved).unwrap();
        check("undone");
        // Although taking over the streams counts as a change.
        assert_eq!(modified(), first);
        assert_eq!(std::fs::read(&path).unwrap(), photo("one"));
        // Neither the new file nor a copy is hidden when the old one was not.
        let plain = scratch.write("b.jpg", &photo("two"));
        scratch.turn(&plain).unwrap();
        let copy = scratch.save(&plain, &copying(brighter(), None)).unwrap();
        for path in [plain, copy.paths[0].clone()] {
            assert_eq!(std::fs::metadata(path).unwrap().file_attributes() & 2, 0);
        }
        assert_eq!(scratch.names(), ["a.jpg", "b (2).jpg", "b.jpg"]);
    }

    #[test]
    fn a_file_that_is_open_elsewhere_is_left_alone() {
        let scratch = Scratch::new("open");
        let path = scratch.write("a.jpg", &photo("one"));
        const READ: u32 = 1;
        const WRITE: u32 = 2;
        const DELETE: u32 = 4;
        let reading = |shared| File::options().read(true).share_mode(shared).open(&path);
        for shared in [0, READ, READ | WRITE] {
            let other = reading(shared).unwrap();
            assert_eq!(code(scratch.turn(&path)), ErrorCode::InUse, "{shared}");
            drop(other);
            assert_eq!(std::fs::read(&path).unwrap(), photo("one"));
        }
        // Somebody who writes would lose what is written.
        let writer = File::options().append(true).open(&path).unwrap();
        assert_eq!(code(scratch.turn(&path)), ErrorCode::InUse);
        drop(writer);
        assert_eq!(scratch.names(), ["a.jpg"]);
        // Whoever allows the file to be deleted does not mind.
        let other = reading(READ | WRITE | DELETE).unwrap();
        scratch.turn(&path).unwrap();
        drop(other);
        assert_eq!(scratch.edit_of(&path), Some(turned(1)));
        let names = scratch.names();
        assert!(names.len() <= 2, "{names:?}");
    }

    #[test]
    fn long_paths_work() {
        let scratch = Scratch::new("long");
        let mut folder = scratch.path("deep");
        for _ in 0..6 {
            folder = folder.join("d".repeat(50));
        }
        std::fs::create_dir_all(&folder).unwrap();
        let path = folder.join("a.jpg");
        std::fs::write(&path, photo("one")).unwrap();
        let saved = scratch.turn(&path).unwrap();
        scratch.save(&path, &copying(turned(1), None)).unwrap();
        assert!(folder.join("a (2).jpg").exists());
        scratch.undo(&saved).unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), photo("one"));
        assert_eq!(std::fs::read_dir(&folder).unwrap().count(), 2);
    }

    #[test]
    fn a_link_stays_a_link() {
        let scratch = Scratch::new("links");
        let target = scratch.folder.join("target.jpg");
        std::fs::write(&target, photo("one")).unwrap();
        let link = scratch.path("link.jpg");
        // Needs a right that administrators have, such as on the computers of the tests.
        std::os::windows::fs::symlink_file(&target, &link).unwrap();
        scratch.turn(&link).unwrap();
        assert!(std::fs::symlink_metadata(&link).unwrap().is_symlink());
        assert_ne!(std::fs::read(&target).unwrap(), photo("one"));
        assert_eq!(scratch.edit_of(&target), Some(turned(1)));
    }
}
