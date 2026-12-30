use super::*;
use crate::clipboard::Content;
use crate::control::Control;
use crate::effects::Effect;
#[cfg(not(windows))]
use crate::effects::Recorder;
#[cfg(not(windows))]
use crate::journal::Running;
use crate::journal::{End, Journal, Step};
use crate::stamp::stamp_of;
use crate::transfer::{Found, Phase, Watch};
use crate::work::Work;
use gf_contracts::Secret;
use gf_contracts::ops::{
    ChecksumAlgorithm, CompressionLevel, Difference, DifferenceKind, OperationKind,
    OperationSummary, Origin,
};
#[cfg(not(windows))]
use gf_contracts::ops::{ConflictDecision, Side, SyncChange};
use std::ffi::OsStr;
use std::fs;
use std::sync::atomic::{AtomicI64, AtomicU32, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, SystemTime};

#[cfg(windows)]
type Real = crate::disk::windows::WindowsDisk;
#[cfg(not(windows))]
type Real = crate::disk::portable::Portable;

/// A folder of its own with a journal for each test.
struct Place {
    root: PathBuf,
    journal: Option<Journal>,
}

impl Place {
    fn new() -> Self {
        static LAST: AtomicU32 = AtomicU32::new(0);
        let number = LAST.fetch_add(1, Ordering::Relaxed);
        let name = format!("gf-works-{}-{number}", std::process::id());
        let root = std::env::temp_dir().join(name);
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(root.join("bin")).unwrap();
        let root = fs::canonicalize(root).unwrap();
        let mut place = Self {
            root,
            journal: None,
        };
        let file = place.at("journal/journal.db");
        place.journal = Some(Journal::open(&file, Arc::new(place.disk())).unwrap());
        place
    }

    #[cfg(not(windows))]
    fn disk(&self) -> Real {
        Real::new(Some(self.at("bin")))
    }

    #[cfg(windows)]
    fn disk(&self) -> Real {
        crate::disk::windows::WindowsDisk
    }

    fn journal(&self) -> &Journal {
        self.journal.as_ref().unwrap()
    }

    fn at(&self, path: &str) -> PathBuf {
        let parts = path.split('/').filter(|part| !part.is_empty());
        parts.fold(self.root.clone(), |path, part| path.join(part))
    }

    /// Creates a file, and its folders.
    fn put(&self, path: &str, text: &str) -> PathBuf {
        let path = self.at(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, text).unwrap();
        path
    }

    fn text(&self, path: &str) -> String {
        fs::read_to_string(self.at(path)).unwrap_or_else(|e| panic!("{path}: {e}"))
    }

    fn has(&self, path: &str) -> bool {
        fs::symlink_metadata(self.at(path)).is_ok()
    }

    /// Everything below a folder, with `/` between the names.
    fn tree(&self, folder: &str) -> Vec<String> {
        let mut found = vec![];
        let root = self.at(folder);
        let mut folders = vec![root.clone()];
        while let Some(folder) = folders.pop() {
            for entry in fs::read_dir(folder).unwrap() {
                let path = entry.unwrap().path();
                let below = path.strip_prefix(&root).unwrap();
                let parts: Vec<_> = below.iter().map(|part| part.to_string_lossy()).collect();
                found.push(parts.join("/"));
                if fs::symlink_metadata(&path).unwrap().is_dir() {
                    folders.push(path);
                }
            }
        }
        found.sort();
        found
    }

    /// The effects that undoing would take back, the first one first.
    fn effects(&self) -> Vec<Effect> {
        let undo = self.journal().undoable().unwrap();
        let effects = undo.map_or(vec![], |undo| undo.effects);
        effects.into_iter().rev().map(|(_, e)| e).collect()
    }

    fn run(&self, work: &mut dyn Work) -> (Vec<ErrorInfo>, Notes) {
        let (result, notes) = self.run_on(&self.disk(), work, &Conflicts::new(None));
        (result.unwrap(), notes)
    }

    fn run_on(
        &self,
        disk: &dyn Disk,
        work: &mut dyn Work,
        conflicts: &Conflicts,
    ) -> (Result<Vec<ErrorInfo>>, Notes) {
        let notes = Notes::default();
        let control = Control::new(Arc::default());
        let running = self.journal().begin(&summary(), Step::Do).unwrap();
        let tools = Tools {
            disk,
            control: &control,
            recorder: &running,
            watch: &notes,
            conflicts,
        };
        let result = work.run(&tools);
        running.finish(End::Done, 0).unwrap();
        assert_eq!(control.items() as i64, notes.items.load(Ordering::Relaxed));
        assert_eq!(control.bytes() as i64, notes.bytes.load(Ordering::Relaxed));
        // Every stamp that was recorded is what the disk says.
        for effect in self.effects() {
            if let Effect::Created { path, stamp, .. } = effect
                && !self.moved_into(&path)
            {
                let now = stamp_of(&self.disk(), &path, &mut || Ok(())).unwrap();
                assert_eq!(now, stamp, "{}", path.display());
            }
        }
        (result, notes)
    }

    fn moved_into(&self, folder: &Path) -> bool {
        self.effects().iter().any(|effect| match effect {
            Effect::Moved { to, .. } | Effect::Created { path: to, .. } => {
                to != folder && to.starts_with(folder)
            }
            _ => false,
        })
    }

    fn no_temporary_files(&self) {
        for path in self.tree("") {
            assert!(!path.contains("~gf-"), "{path}");
        }
    }
}

impl Drop for Place {
    fn drop(&mut self) {
        self.journal = None;
        let _ = fs::remove_dir_all(&self.root);
    }
}

fn summary() -> OperationSummary {
    OperationSummary {
        kind: OperationKind::Create,
        origin: Origin::User,
        source: None,
        target: None,
        sample: None,
    }
}

#[derive(Default)]
struct Notes {
    items: AtomicI64,
    bytes: AtomicI64,
    seen: Mutex<Vec<String>>,
    checksums: Mutex<Vec<(String, String)>>,
    differences: Mutex<Vec<Difference>>,
    /// Paths that were shown.
    current: Mutex<Vec<PathBuf>>,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap()
}

impl Notes {
    fn note(&self, what: &str, path: &Path) {
        let name = path.file_name().unwrap().to_string_lossy();
        lock(&self.seen).push(format!("{what} {name}"));
    }
}

impl Watch for Notes {
    fn total(&self, items: i64, bytes: i64) {
        self.items.fetch_add(items, Ordering::Relaxed);
        self.bytes.fetch_add(bytes, Ordering::Relaxed);
    }
    fn current(&self, path: &Path) {
        lock(&self.current).push(path.to_owned());
    }
    fn phase(&self, _: Phase) {}
    fn conflicts(&self) {}
    fn created(&self, path: &Path) {
        self.note("created", path);
    }
    fn moved(&self, _: &Path, to: &Path) {
        self.note("moved", to);
    }
    fn removed(&self, path: &Path) {
        self.note("removed", path);
    }
    fn found(&self, found: Found) {
        match found {
            Found::Checksum(_, found) => lock(&self.checksums).push((found.path, found.value)),
            Found::Difference(found) => lock(&self.differences).push(found),
        }
    }
}

fn codes(errors: &[ErrorInfo]) -> Vec<ErrorCode> {
    errors.iter().map(|error| error.code).collect()
}

#[test]
fn copying_and_moving_put_items_into_a_folder() {
    let place = Place::new();
    let file = place.put("a/报告.txt", "one");
    place.put("a/folder/x.txt", "x");
    fs::create_dir(place.at("b")).unwrap();
    let items = vec![file.clone(), place.at("a/folder"), place.at("a/missing")];
    let mut copy = Transfers::copy(items, &place.at("b"), true).unwrap();
    let (errors, _) = place.run(&mut copy);
    assert_eq!(codes(&errors), [ErrorCode::NotFound]);
    assert_eq!(
        place.tree("b"),
        ["folder", "folder/x.txt", "报告.txt"].map(String::from)
    );
    // Only what failed is tried again.
    place.put("a/missing", "late");
    let (errors, notes) = place.run(&mut copy);
    assert_eq!(codes(&errors), []);
    assert_eq!(*lock(&notes.seen), ["created missing"]);

    // In the same folder the copy gets a number.
    let mut copy = Transfers::copy(vec![file.clone()], &place.at("a"), false).unwrap();
    assert_eq!(place.run(&mut copy).0, []);
    assert_eq!(place.text("a/报告 (2).txt"), "one");

    let mut relocate = Transfers::relocate(vec![file], &place.at("b/folder"), false).unwrap();
    assert_eq!(place.run(&mut relocate).0, []);
    assert!(place.has("b/folder/报告.txt") && !place.has("a/报告.txt"));
    place.no_temporary_files();
}

#[test]
fn a_new_folder_takes_items_and_never_an_existing_name() {
    let place = Place::new();
    let item = place.put("one.txt", "one");
    let mut create = CreateFolder::new(&place.root, "新建", vec![item.clone()]).unwrap();
    let (errors, notes) = place.run(&mut create);
    assert_eq!(errors, []);
    assert_eq!(*lock(&notes.seen), ["created 新建", "moved one.txt"]);
    assert_eq!(place.text("新建/one.txt"), "one");
    let effects = place.effects();
    assert!(matches!(&effects[0], Effect::Created { stamp, .. } if stamp.items == 1));
    assert!(matches!(&effects[1], Effect::Moved { from, .. } if *from == item));

    let mut create = CreateFolder::new(&place.root, "新建", vec![]).unwrap();
    let (errors, _) = place.run(&mut create);
    assert_eq!(codes(&errors), [ErrorCode::AlreadyExists]);
    // Another attempt after the name became free.
    fs::rename(place.at("新建"), place.at("old")).unwrap();
    assert_eq!(place.run(&mut create).0, []);
    assert!(CreateFolder::new(&place.root, "a/b", vec![]).is_err());
}

#[test]
fn a_new_file_is_empty_or_like_its_template_and_never_replaces() {
    let place = Place::new();
    let template = place.put("template.docx", "template");
    let old = SystemTime::UNIX_EPOCH + Duration::from_secs(1_000_000_000);
    let file = fs::File::options().write(true).open(&template).unwrap();
    file.set_modified(old).unwrap();
    drop(file);
    let create = |name, template| {
        CreateFile::new(&place.root, name, template).map(|mut c| place.run(&mut c).0)
    };
    assert_eq!(create("empty.txt", None).unwrap(), []);
    assert_eq!(place.text("empty.txt"), "");
    assert_eq!(place.effects().len(), 1);
    assert_eq!(create("新.docx", Some(template)).unwrap(), []);
    assert_eq!(place.text("新.docx"), "template");
    let modified = fs::metadata(place.at("新.docx"))
        .unwrap()
        .modified()
        .unwrap();
    assert!(
        modified > old + Duration::from_secs(1),
        "the new file is new"
    );

    let errors = create("新.docx", None).unwrap();
    assert_eq!(errors[0].code, ErrorCode::AlreadyExists);
    assert_eq!(errors[0].path, Some(shown(&place.at("新.docx"))));
    assert_eq!(place.text("新.docx"), "template");
    let errors = create("x.docx", Some(place.at("gone"))).unwrap();
    assert_eq!(errors[0].path, Some(shown(&place.at("gone"))));
    assert!(create("a:b", None).is_err());
    place.no_temporary_files();
}

#[test]
fn clipboard_contents_and_shortcuts_get_a_number_when_the_name_is_taken() {
    let place = Place::new();
    place.put("图.png", "old");
    let content = || Content {
        bytes: b"new".into(),
        extension: "png",
    };
    let work = CreateFromClipboard::new(&place.root, Some("图".into())).unwrap();
    assert_eq!(place.run(&mut work.with(content())).0, []);
    assert_eq!(place.text("图 (2).png"), "new");
    let work = CreateFromClipboard::new(&place.at("bin"), None).unwrap();
    assert_eq!(place.run(&mut work.with(content())).0, []);
    assert!(place.tree("bin")[0].ends_with(".png"));

    /// Makes shortcuts without the help of Windows.
    struct Links(CreateShortcut);
    impl Work for Links {
        fn run(&mut self, tools: &Tools<'_>) -> Result<Vec<ErrorInfo>> {
            self.0.create(tools, &|path: &Path| {
                let there = fs::metadata(path).map_err(|e| failed(&e, path));
                there.map(|_| shown(path).into_bytes())
            })
        }
    }
    fs::create_dir(place.at("to")).unwrap();
    let items = vec![place.at("图.png"), place.at("bin"), place.at("later")];
    let mut links = Links(CreateShortcut::new(items.clone(), &place.at("to")));
    assert_eq!(codes(&place.run(&mut links).0), [ErrorCode::NotFound]);
    place.put("later", "");
    assert_eq!(place.run(&mut links).0, []);
    let mut again = Links(CreateShortcut::new(items[..1].into(), &place.at("to")));
    assert_eq!(place.run(&mut again).0, []);
    let expected = ["bin.lnk", "later.lnk", "图.png (2).lnk", "图.png.lnk"];
    assert_eq!(place.tree("to"), expected.map(String::from));
    place.no_temporary_files();
}

#[test]
fn deleting_for_good_goes_on_after_a_failure_and_follows_no_links() {
    let place = Place::new();
    for n in 0..5 {
        place.put(&format!("a/{n}/deep/{n}.txt"), "x");
    }
    let locked = place.put("a/2/locked.txt", "x");
    let mut permissions = fs::metadata(&locked).unwrap().permissions();
    permissions.set_readonly(true);
    fs::set_permissions(&locked, permissions).unwrap();
    let kept = place.put("kept/file", "x");
    #[cfg(unix)]
    std::os::unix::fs::symlink(place.at("kept"), place.at("a/link")).unwrap();
    // What is inside another item goes with it.
    let items = vec![
        place.at("a/1"),
        place.at("a"),
        kept.clone(),
        place.at("gone"),
    ];
    let mut delete = DeletePermanently::new(items).unwrap();
    let (errors, notes) = place.run(&mut delete);
    assert_eq!(codes(&errors), [ErrorCode::NotFound]);
    assert_eq!(*lock(&notes.seen), ["removed a", "removed file"]);
    assert!(!place.has("a") && place.has("kept"));
    assert!(place.effects().is_empty(), "cannot be undone");
    let drive = place.root.ancestors().last().unwrap().to_owned();
    assert!(DeletePermanently::new(vec![drive]).is_err());
}

#[test]
fn checksums_reach_every_file_and_agree_with_published_ones() {
    let place = Place::new();
    let abc = place.put("abc", "abc");
    place.put("folder/deep/empty", "");
    let items = vec![abc.clone(), place.at("folder"), place.at("gone")];
    let algorithms = if cfg!(windows) {
        vec![
            (ChecksumAlgorithm::Md5, "900150983cd24fb0d6963f7d28e17f72"),
            (
                ChecksumAlgorithm::Sha1,
                "a9993e364706816aba3e25717850c26c9cd0d89d",
            ),
            (
                ChecksumAlgorithm::Sha256,
                "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad",
            ),
            (
                ChecksumAlgorithm::Sha512,
                "ddaf35a193617abacc417349ae20413112e6fa4e89a97ea20a9eeee64b55d39a\
                 2192992a274fc1a836ba3c23a3feebbd454d4423643ce80e2a9ac94fa54ca49f",
            ),
        ]
    } else {
        // Only the sum, see `checksum`.
        vec![(ChecksumAlgorithm::Md5, "00000126")]
    };
    for (algorithm, expected) in algorithms {
        let mut checksum = Checksum::new(items.clone(), algorithm);
        let (errors, notes) = place.run(&mut checksum);
        assert_eq!(codes(&errors), [ErrorCode::NotFound]);
        let found = lock(&notes.checksums);
        assert_eq!(found[0], (shown(&abc), expected.into()));
        assert_eq!(found[1].0, shown(&place.at("folder/deep/empty")));
        assert_eq!(found.len(), 2);
        drop(found);
        let (errors, notes) = place.run(&mut checksum);
        assert_eq!(errors.len(), 1, "only the missing one");
        assert!(lock(&notes.checksums).is_empty());
    }
}

/// Two folders with every kind of difference.
fn different(place: &Place) {
    for (path, text) in [
        ("l/same.txt", "same"),
        ("r/same.txt", "same"),
        ("l/only/deep/a.txt", "a"),
        ("r/sub/right.txt", "right"),
        ("l/sub/newer.txt", "newer"),
        ("r/sub/newer.txt", "old"),
        ("l/sub/hidden.txt", "abcd"),
        ("r/sub/hidden.txt", "abxd"),
        ("l/kind", "file"),
        ("r/kind/x", "folder"),
    ] {
        place.put(path, text);
    }
    let now = SystemTime::now();
    let old = now - Duration::from_secs(100);
    for (path, date) in [
        ("l/same.txt", old),
        // As exact as a memory stick.
        ("r/same.txt", old + Duration::from_secs(1)),
        ("r/sub/newer.txt", old),
        ("l/sub/hidden.txt", old),
        ("r/sub/hidden.txt", old),
    ] {
        let file = fs::File::options().write(true).open(place.at(path));
        file.unwrap().set_modified(date).unwrap();
    }
}

fn compare(place: &Place, contents: bool) -> Vec<Difference> {
    let mut compare = Compare::new(place.at("l"), place.at("r"), contents).unwrap();
    let (errors, notes) = place.run(&mut compare);
    assert_eq!(errors, []);
    lock(&notes.differences).clone()
}

#[test]
fn comparing_finds_every_difference_once() {
    use DifferenceKind::{Different, NewerLeft, OnlyLeft, OnlyRight};
    let place = Place::new();
    different(&place);
    let found = |contents| {
        let differences = compare(&place, contents).into_iter();
        let mut found: Vec<_> = differences
            .map(|d| (d.path.replace('\\', "/"), d.kind))
            .collect();
        found.sort_by(|a, b| a.0.cmp(&b.0));
        found
    };
    let mut expected = vec![
        ("kind".into(), Different),
        ("only".into(), OnlyLeft),
        ("sub/newer.txt".into(), NewerLeft),
        ("sub/right.txt".into(), OnlyRight),
    ];
    assert_eq!(found(false), expected);
    // Same size and date, other contents.
    expected.insert(2, ("sub/hidden.txt".into(), Different));
    assert_eq!(found(true), expected);
    assert!(Compare::new(place.at("l"), place.at("l"), false).is_err());
    let mut wrong = Compare::new(place.at("l/kind"), place.at("r"), false).unwrap();
    let (result, _) = place.run_on(&place.disk(), &mut wrong, &Conflicts::new(None));
    assert_eq!(result.unwrap_err().code, ErrorCode::NotAFolder);
}

#[cfg(not(windows))]
fn change(difference: &Difference, to: Side) -> SyncChange {
    SyncChange {
        difference: difference.clone(),
        to,
    }
}

// Replaced files go to the recycle bin, which only the real Windows has.
#[cfg(not(windows))]
#[test]
fn synchronising_copies_only_what_is_still_as_it_was_compared() {
    let place = Place::new();
    different(&place);
    let changes: Vec<SyncChange> = compare(&place, true)
        .iter()
        .map(|difference| match difference.kind {
            DifferenceKind::OnlyRight => change(difference, Side::Left),
            _ => change(difference, Side::Right),
        })
        .collect();
    place.put("l/sub/hidden.txt", "changed since");
    let new = |changes| Synchronise::new(place.at("l"), place.at("r"), changes, true);
    let mut work = new(changes.clone()).unwrap();
    let (mut errors, _) = place.run(&mut work);
    errors.sort_by(|a, b| a.path.cmp(&b.path));
    assert_eq!(
        codes(&errors),
        [ErrorCode::Changed, ErrorCode::AlreadyExists]
    );
    assert_eq!(place.text("r/only/deep/a.txt"), "a");
    assert_eq!(place.text("r/sub/newer.txt"), "newer");
    assert_eq!(place.text("l/sub/right.txt"), "right");
    assert_eq!(place.text("r/sub/hidden.txt"), "abxd");
    // The replaced file is kept.
    assert_eq!(place.tree("bin"), ["0-newer.txt"]);
    // Trying again changes nothing.
    assert_eq!(place.run(&mut work).0.len(), 2);

    for path in ["../x", "/x", "", "a/../../x", "a:b"] {
        let mut changes = vec![changes[0].clone()];
        changes[0].difference.path = path.into();
        assert!(new(changes).is_err(), "{path}");
    }
}

fn zip(place: &Place, name: &str, password: Option<&str>) -> PathBuf {
    let items = vec![place.at("in/文件夹"), place.at("in/one.txt")];
    let password = password.map(|password| Secret(password.into()));
    let archive = place.at(name);
    let level = CompressionLevel::Normal;
    let mut work = Compress::new(items, archive.clone(), level, password).unwrap();
    let (errors, notes) = place.run(&mut work);
    assert_eq!(errors, []);
    let name = name.rsplit('/').next().unwrap();
    assert_eq!(*lock(&notes.seen), [format!("created {name}")]);
    archive
}

fn packed(place: &Place) {
    place.put("in/文件夹/deep/x.txt", "x");
    place.put("in/文件夹/y.txt", "y");
    place.put("in/one.txt", "one");
}

#[test]
fn an_archive_is_packed_and_unpacked_again() {
    let place = Place::new();
    packed(&place);
    let whole = [
        "one.txt",
        "文件夹",
        "文件夹/deep",
        "文件夹/deep/x.txt",
        "文件夹/y.txt",
    ];
    for name in ["a.zip", "b.7z", "c.tar.gz", "d.tar"] {
        // Inside the folder that is being packed.
        let archive = zip(&place, &format!("in/文件夹/{name}"), None);
        let to = place.at(&format!("to-{name}"));
        fs::create_dir(&to).unwrap();
        let mut work = Extract::new(vec![archive.clone()], &to, vec![], false, None);
        let (errors, _) = place.run(&mut work);
        assert_eq!(errors, []);
        assert_eq!(place.tree(&format!("to-{name}")), whole);
        assert!(!place.effects().is_empty());

        // Into a folder of its own, and only a part.
        let part = vec!["文件夹/deep".to_owned()];
        let mut work = Extract::new(vec![archive.clone()], &to, part, true, None);
        assert_eq!(place.run(&mut work).0, []);
        let own = name.split('.').next().unwrap();
        assert_eq!(
            place.text(&format!("to-{name}/{own}/文件夹/deep/x.txt")),
            "x"
        );
        assert!(!place.has(&format!("to-{name}/{own}/one.txt")));
        fs::remove_file(archive).unwrap();
    }
    place.no_temporary_files();
    let new = |name, password: Option<&str>| {
        let password = password.map(|p| Secret(p.into()));
        Compress::new(vec![], place.at(name), CompressionLevel::Fast, password)
    };
    for (name, password) in [("x.rar", None), ("x", None), ("x.tar", Some("p"))] {
        let error = new(name, password).err().unwrap();
        assert_eq!(error.code, ErrorCode::Unsupported);
    }
}

#[test]
fn a_missing_or_wrong_password_leaves_nothing_behind() {
    let place = Place::new();
    packed(&place);
    fs::create_dir(place.at("to")).unwrap();
    for name in ["a.zip", "b.7z"] {
        let archive = zip(&place, name, Some("秘密"));
        for (password, right) in [(None, false), (Some("falsch"), false), (Some("秘密"), true)] {
            let secret = password.map(|p: &str| Secret(p.into()));
            let archives = vec![archive.clone()];
            let mut work = Extract::new(archives, &place.at("to"), vec![], true, secret);
            let (errors, _) = place.run(&mut work);
            if right {
                assert_eq!(errors, []);
                continue;
            }
            assert_eq!(codes(&errors), [ErrorCode::PasswordRequired]);
            assert_eq!(errors[0].path, Some(shown(&archive)));
            assert!(!format!("{errors:?}").contains("falsch"));
            let own = name.split('.').next().unwrap();
            assert!(!place.has(&format!("to/{own}")));
        }
    }
    assert_eq!(place.text("to/b/文件夹/y.txt"), "y");
    place.no_temporary_files();
}

#[test]
fn names_of_archives_become_names_of_folders() {
    for (name, folder) in [
        ("a.zip", "a"),
        ("a.b.zip", "a.b"),
        ("a.TAR.gz", "a"),
        ("a.part01.rar", "a"),
        ("a.party.rar", "a.party"),
        ("a .zip", "a"),
        (".zip", "archive"),
        ("nul.zip", "archive"),
        ("a", "a"),
    ] {
        assert_eq!(archives::own_folder(OsStr::new(name)), folder, "{name}");
    }
}

/// With the recycle bin of this computer; touches only what the test put there.
#[cfg(windows)]
#[test]
fn an_item_goes_to_the_recycle_bin_and_is_restored_or_deleted_there() {
    let place = Place::new();
    place.put("folder/报告.txt", "text");
    let id = |place: &Place| {
        let mut effects = place.effects();
        let Some(Effect::Recycled { bin, .. }) = effects.pop() else {
            panic!("{effects:?}");
        };
        (shown(&bin), bin)
    };
    let mut recycle = Recycle::new(vec![place.at("folder")]);
    assert_eq!(place.run(&mut recycle).0, []);
    assert!(!place.has("folder"));
    let (first, bin) = id(&place);
    let mut restore = Restore::new(&[first]).unwrap();
    assert_eq!(place.run(&mut restore).0, []);
    assert_eq!(place.text("folder/报告.txt"), "text");
    assert!(crate::recycle::list().iter().all(|item| item.place != bin));
    assert!(crate::recycle::original(&bin).is_err());

    assert_eq!(place.run(&mut Recycle::new(vec![place.at("folder")])).0, []);
    let (second, bin) = id(&place);
    assert_eq!(place.run(&mut Purge::new(&[second]).unwrap()).0, []);
    assert!(!bin.exists() && !place.has("folder"));
    assert!(Purge::new(&[]).is_err());
    assert!(Purge::new(&[shown(&place.root)]).is_err());
}

/// What needs a recycle bin, attributes of the test disk, or a fault at a certain step.
#[cfg(not(windows))]
mod portable {
    use super::*;
    use crate::disk::faulty::{Fault, Faulty};
    use crate::disk::portable::{Portable, READ_ONLY};

    #[test]
    fn recycling_records_every_place_and_reports_what_stays() {
        let place = Place::new();
        let items: Vec<PathBuf> = (0..150)
            .map(|n| place.put(&format!("a/{n}"), "x"))
            .chain([place.at("a/gone")])
            .collect();
        let mut work = Recycle::new(items);
        let (errors, _) = place.run(&mut work);
        assert_eq!(codes(&errors), [ErrorCode::NotFound]);
        let effects = place.effects();
        assert_eq!(effects.len(), 150);
        for effect in effects {
            assert!(matches!(effect, Effect::Recycled { bin, .. } if bin.exists()));
        }
        // Inside another item, and twice.
        let items = ["a", "a/x", "a", "b"].map(|item| place.at(item));
        assert_eq!(outermost(items.into()), [place.at("a"), place.at("b")]);

        let file = place.put("file", "x");
        let disk = Portable::new(None);
        let mut work = Recycle::new(vec![file]);
        let (result, _) = place.run_on(&disk, &mut work, &Conflicts::new(None));
        assert_eq!(codes(&result.unwrap()), [ErrorCode::NoRecycleBin]);
        assert!(place.has("file"));
    }

    #[test]
    fn restoring_creates_missing_folders_and_asks_about_taken_names() {
        /// `bin/0-a%b` came from `a/b`.
        fn original(path: &Path) -> Result<PathBuf> {
            let root = path.parent().and_then(Path::parent).unwrap();
            let name = path.file_name().unwrap().to_str().unwrap();
            let path = name.split_once('-').unwrap().1.split('%');
            Ok(path.fold(root.to_owned(), |path, part| path.join(part)))
        }
        let place = Place::new();
        place.put("bin/0-gone%deep%x.txt", "x");
        place.put("bin/1-folder%inner.txt", "inner");
        place.put("bin/2-folder/outer.txt", "outer");
        place.put("bin/3-taken.txt", "restored");
        place.put("taken.txt", "present");
        let places = fs::read_dir(place.at("bin")).unwrap();
        let places: Vec<PathBuf> = places.map(|entry| entry.unwrap().path()).collect();
        let mut work = Restore::of(places, original);
        let conflicts = Conflicts::new(None);
        let ((result, notes), asked) = std::thread::scope(|scope| {
            let answer = scope.spawn(|| {
                loop {
                    if let [conflict] = &*conflicts.open(10) {
                        let decision = ConflictDecision {
                            conflict: conflict.id,
                            resolution: Resolution::KeepBoth,
                        };
                        conflicts.decide(&[decision], None).unwrap();
                        return conflict.incoming.path.clone();
                    }
                    std::thread::sleep(Duration::from_millis(5));
                }
            });
            let done = place.run_on(&place.disk(), &mut work, &conflicts);
            (done, answer.join().unwrap())
        });
        assert_eq!(result.unwrap(), []);
        assert_eq!(asked, shown(&place.at("taken.txt")));
        assert_eq!(place.text("gone/deep/x.txt"), "x");
        assert_eq!(place.text("folder/outer.txt"), "outer");
        assert_eq!(place.text("folder/inner.txt"), "inner");
        assert_eq!(place.text("taken (2).txt"), "restored");
        assert!(place.tree("bin").is_empty());
        let shown = lock(&notes.current);
        assert!(shown.iter().all(|path| !path.starts_with(place.at("bin"))));
    }

    #[test]
    fn attributes_change_where_they_differ_and_are_recorded() {
        let place = Place::new();
        for n in 0..(GROUP + 10) {
            place.put(&format!("a/{}/{n}", n % 7), "x");
        }
        let read_only = |path: &str| {
            fs::metadata(place.at(path))
                .unwrap()
                .permissions()
                .readonly()
        };
        let set = |on| SetAttributes::new(vec![place.at("a")], Some(on), None, true);
        assert_eq!(place.run(&mut set(true)).0, []);
        assert_eq!(place.effects().len(), GROUP + 10);
        assert!(read_only("a/3/3") && !read_only("a/3"));
        place.put("a/new", "x");
        assert_eq!(place.run(&mut set(true)).0, []);
        assert!(matches!(
            place.effects()[..],
            [Effect::Attributes {
                before: 0,
                after: READ_ONLY,
                ..
            }]
        ));
        assert_eq!(place.run(&mut set(false)).0, []);
        assert!(!read_only("a/3/3") && !read_only("a/new"));
    }

    /// Fails to record anything once the disk crashed.
    struct Lost<'a>(&'a Running, &'a Faulty<Portable>);

    impl Lost<'_> {
        fn check(&self) -> Result<()> {
            if self.1.crashed() {
                return Err(ErrorCode::Internal.into());
            }
            Ok(())
        }
    }

    impl Recorder for Lost<'_> {
        fn prefix(&self) -> &str {
            self.0.prefix()
        }
        fn staging(&self, folder: &Path) -> Result<()> {
            self.check()?;
            self.0.staging(folder)
        }
        fn announce(&self, changes: &[(Effect, Option<PathBuf>)]) -> Result<Vec<u64>> {
            self.check()?;
            self.0.announce(changes)
        }
        fn settle(&self, results: &[(u64, Option<Effect>)]) -> Result<()> {
            self.check()?;
            self.0.settle(results)
        }
    }

    /// What is tested step by step: how the files are prepared, the work, and the checks after
    /// it ended somewhere and after another attempt completed it.
    struct Case {
        prepare: fn(&Place),
        work: fn(&Place) -> Box<dyn Work>,
        always: fn(&Place, usize),
        done: fn(&Place),
    }

    const CASES: [Case; 5] = [
        Case {
            prepare: |place| {
                packed(place);
                zip(place, "a.zip", None);
                place.put("to/one.txt", "existing");
            },
            work: |place| {
                let archives = vec![place.at("a.zip")];
                Box::new(Extract::new(archives, &place.at("to"), vec![], false, None))
            },
            always: |place, step| {
                // Complete or not there, and what was replaced is kept.
                for (path, text) in [("文件夹/deep/x.txt", "x"), ("文件夹/y.txt", "y")] {
                    let path = format!("to/{path}");
                    assert!(!place.has(&path) || place.text(&path) == text, "{step}");
                }
                let bin = place.tree("bin");
                let kept = bin.iter().any(|name| name.ends_with("one.txt"));
                let there = place.has("to/one.txt") && place.text("to/one.txt") == "existing";
                assert!(kept || there, "{step}");
                assert!(!there || !kept, "{step}");
            },
            done: |place| {
                assert_eq!(place.text("to/one.txt"), "one");
                assert_eq!(place.text("to/文件夹/deep/x.txt"), "x");
            },
        },
        Case {
            prepare: |place| {
                packed(place);
                place.put("a.zip", "existing");
            },
            work: |place| {
                let items = vec![place.at("in")];
                let level = CompressionLevel::Fast;
                Box::new(Compress::new(items, place.at("a.zip"), level, None).unwrap())
            },
            always: |place, step| {
                let kept = place.tree("bin").iter().any(|name| name.ends_with("a.zip"));
                let there = place.has("a.zip");
                assert!(kept || there, "{step}");
                if kept && there {
                    let control = Control::new(Arc::default());
                    crate::archive::list(&place.at("a.zip"), None, &control).unwrap();
                }
            },
            done: |place| assert!(place.text("a.zip.txt") == "PK"),
        },
        Case {
            prepare: |place| {
                place.put("template", "template");
            },
            work: |place| {
                let template = Some(place.at("template"));
                Box::new(CreateFile::new(&place.root, "new.txt", template).unwrap())
            },
            always: |place, step| {
                assert!(
                    !place.has("new.txt") || place.text("new.txt") == "template",
                    "{step}"
                );
            },
            done: |place| assert!(place.has("new.txt")),
        },
        Case {
            prepare: |place| {
                place.put("a/one", "one");
                place.put("a/two/x", "x");
            },
            work: |place| {
                let items = vec![place.at("a/one"), place.at("a/two")];
                Box::new(CreateFolder::new(&place.root, "new", items).unwrap())
            },
            always: |place, step| {
                assert!(place.has("a/one") != place.has("new/one"), "{step}");
                assert!(place.has("a/two/x") != place.has("new/two/x"), "{step}");
            },
            done: |place| assert!(place.has("new/one") && place.has("new/two/x")),
        },
        Case {
            prepare: |place| {
                place.put("a/one", "one");
                place.put("a/two/x", "x");
            },
            work: |place| Box::new(Recycle::new(vec![place.at("a/one"), place.at("a/two")])),
            always: |place, step| {
                let bin = place.tree("bin").join(" ");
                assert!(place.has("a/one") != bin.contains("-one"), "{step}");
                assert!(place.has("a/two/x") != bin.contains("-two/x"), "{step}");
            },
            done: |place| assert!(place.tree("a").is_empty()),
        },
    ];

    fn each_case(check: impl Fn(usize, &Case) + Sync) {
        std::thread::scope(|scope| {
            for (number, case) in CASES.iter().enumerate() {
                let check = &check;
                scope.spawn(move || check(number, case));
            }
        });
    }

    #[test]
    fn a_crash_at_any_step_leaves_everything_complete_and_recorded() {
        each_case(|number, case| {
            let mut step = 1;
            loop {
                let place = Place::new();
                (case.prepare)(&place);
                let before = place.tree("");
                let disk = Faulty::new(place.disk(), step, Fault::Crash);
                let running = place.journal().begin(&summary(), Step::Do).unwrap();
                let conflicts = Conflicts::new(Some(Resolution::Replace));
                let tools = Tools {
                    disk: &disk,
                    control: &Control::new(Arc::default()),
                    recorder: &Lost(&running, &disk),
                    watch: &Notes::default(),
                    conflicts: &conflicts,
                };
                let _ = (case.work)(&place).run(&tools);
                drop(running);
                let recovered = place.journal().recover().unwrap();
                assert_eq!(recovered.waiting, 0, "case {number}, step {step}");
                (case.always)(&place, step);
                place.no_temporary_files();
                // Whatever is new can be undone.
                let known: Vec<PathBuf> = place
                    .effects()
                    .into_iter()
                    .filter_map(|effect| match effect {
                        Effect::Created { path, .. } | Effect::Moved { to: path, .. } => Some(path),
                        _ => None,
                    })
                    .collect();
                for path in place.tree("") {
                    let new = !before.contains(&path);
                    let path = place.at(&path);
                    let recorded = known.iter().any(|known| path.starts_with(known));
                    let ours =
                        path.starts_with(place.at("bin")) || path.starts_with(place.at("journal"));
                    assert!(
                        !new || recorded || ours,
                        "case {number}, step {step}: {path:?}"
                    );
                }
                if !disk.reached() {
                    break;
                }
                step += 1;
            }
            assert!(step > 2, "case {number}: {step}");
        });
    }

    #[test]
    fn another_attempt_completes_the_work_after_an_error_at_any_step() {
        each_case(|number, case| {
            let mut step = 1;
            loop {
                let place = Place::new();
                (case.prepare)(&place);
                let kind = ErrorKind::PermissionDenied;
                let disk = Faulty::new(place.disk(), step, Fault::Error(kind));
                let mut work = (case.work)(&place);
                let rest = || Conflicts::new(Some(Resolution::Replace));
                let (first, _) = place.run_loosely(&disk, &mut *work, &rest());
                (case.always)(&place, step);
                if !first.unwrap().is_empty() {
                    let (second, _) = place.run_loosely(&disk, &mut *work, &rest());
                    assert_eq!(second.unwrap(), [], "case {number}, step {step}");
                }
                if number == 1 {
                    let head = fs::read(place.at("a.zip")).unwrap();
                    place.put("a.zip.txt", &String::from_utf8_lossy(&head[..2]));
                }
                (case.done)(&place);
                place.no_temporary_files();
                if !disk.reached() {
                    break;
                }
                step += 1;
            }
        });
    }

    impl Place {
        /// Without checking the progress, because counting leaves out what cannot be read.
        fn run_loosely(
            &self,
            disk: &dyn Disk,
            work: &mut dyn Work,
            conflicts: &Conflicts,
        ) -> (Result<Vec<ErrorInfo>>, Notes) {
            let notes = Notes::default();
            let running = self.journal().begin(&summary(), Step::Do).unwrap();
            let tools = Tools {
                disk,
                control: &Control::new(Arc::default()),
                recorder: &running,
                watch: &notes,
                conflicts,
            };
            let result = work.run(&tools);
            running.finish(End::Done, 0).unwrap();
            (result, notes)
        }
    }

    #[test]
    fn cancelling_ends_every_operation_and_removes_unfinished_work() {
        let place = Place::new();
        packed(&place);
        zip(&place, "a.zip", None);
        fs::create_dir(place.at("to")).unwrap();
        let all = || vec![place.at("in")];
        let works: Vec<Box<dyn Work>> = vec![
            Box::new(Transfers::copy(all(), &place.at("to"), false).unwrap()),
            Box::new(CreateFile::new(&place.root, "new", None).unwrap()),
            Box::new(Recycle::new(all())),
            Box::new(DeletePermanently::new(all()).unwrap()),
            Box::new(SetAttributes::new(all(), Some(true), None, true)),
            Box::new(Checksum::new(all(), ChecksumAlgorithm::Md5)),
            Box::new(Compare::new(place.at("in"), place.at("to"), true).unwrap()),
            Box::new(Extract::new(
                vec![place.at("a.zip")],
                &place.at("to"),
                vec![],
                true,
                None,
            )),
            Box::new(
                Compress::new(all(), place.at("b.zip"), CompressionLevel::Fast, None).unwrap(),
            ),
        ];
        let before = place.tree("");
        for (number, mut work) in works.into_iter().enumerate() {
            let control = Control::new(Arc::default());
            control.cancel();
            let running = place.journal().begin(&summary(), Step::Do).unwrap();
            let conflicts = Conflicts::new(None);
            let tools = Tools {
                disk: &place.disk(),
                control: &control,
                recorder: &running,
                watch: &Notes::default(),
                conflicts: &conflicts,
            };
            let error = work.run(&tools).unwrap_err();
            assert_eq!(error.code, ErrorCode::Cancelled, "{number}");
            running.finish(End::Cancelled, 0).unwrap();
        }
        assert_eq!(place.tree(""), before);
    }
}
