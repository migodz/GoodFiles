use super::*;
use std::fs;
use std::path::Path;
use std::sync::atomic::{AtomicU32, Ordering};

/// A folder that is removed at the end.
struct Folder(PathBuf);

impl Folder {
    fn new() -> Self {
        static LAST: AtomicU32 = AtomicU32::new(0);
        let number = LAST.fetch_add(1, Ordering::Relaxed);
        let name = format!("gf-search-{}-{number}", std::process::id());
        let folder = std::env::temp_dir().join(name);
        let _ = fs::remove_dir_all(&folder);
        fs::create_dir_all(folder.join("files")).unwrap();
        // As Windows reports it, without short names.
        let folder = fs::canonicalize(folder).unwrap();
        let text = folder.to_str().unwrap().trim_start_matches(r"\\?\");
        Self(PathBuf::from(text))
    }

    fn files(&self) -> PathBuf {
        self.0.join("files")
    }

    fn write(&self, path: &str) {
        let path = self.files().join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, "text").unwrap();
    }

    fn setup(&self) -> Setup {
        Setup {
            path: self.files().to_str().unwrap().to_owned(),
            file: self.0.join("index").join("files.names"),
            excluded: Excluded::default(),
            paused: false,
            times: Times {
                gather: Duration::from_millis(20),
                check: Duration::from_millis(50),
                retry: Duration::from_millis(50),
                save: Duration::from_secs(3600),
                start: Duration::ZERO,
            },
            delay: Duration::ZERO,
            quiet_for: Box::new(|| Duration::MAX),
            changed: Box::new(|| {}),
        }
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn read(bytes: &[u8]) -> std::io::Result<Store> {
    Store::read(&mut &*bytes, bytes.len() as u64)
}

/// What the latest file has.
fn last_saved(file: &Path) -> Vec<u8> {
    let (_, path) = saved(file).swap_remove(0);
    fs::read(path).unwrap()
}

/// Tries again: on Windows a folder cannot be moved or removed while something in it is read.
fn insist<T>(change: impl Fn() -> std::io::Result<T>) -> T {
    let began = Instant::now();
    loop {
        match change() {
            Ok(done) => return done,
            Err(error) => assert!(began.elapsed() < Duration::from_secs(10), "{error}"),
        }
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// Relative paths with sizes, sorted.
fn known(store: &RwLock<Store>) -> Vec<String> {
    let store = store.read().unwrap();
    let mut paths: Vec<String> = (1..store.slots())
        .filter(|&id| !store.is_gone(id))
        .map(|id| {
            let path = store.path(id);
            assert_eq!(store.find(&path), Some(id), "{path}");
            format!("{} {:?}", &path[store.root().len() + 1..], store.size(id))
        })
        .collect();
    paths.sort();
    assert_eq!(paths.len(), store.len());
    paths
}

fn on_disk(folder: &Path) -> Vec<String> {
    fn add(root: &Path, folder: &Path, paths: &mut Vec<String>) {
        for item in fs::read_dir(folder).unwrap() {
            let path = item.unwrap().path();
            let size = path.is_file().then(|| fs::metadata(&path).unwrap().len());
            let name = path.strip_prefix(root).unwrap().to_str().unwrap();
            paths.push(format!("{name} {size:?}"));
            if path.is_dir() {
                add(root, &path, paths);
            }
        }
    }
    let mut paths = vec![];
    add(folder, folder, &mut paths);
    paths.sort();
    paths
}

/// Waits for something that happens on another thread.
fn wait_for(what: &str, done: impl Fn() -> bool) {
    let began = Instant::now();
    while !done() {
        assert!(began.elapsed() < Duration::from_secs(10), "{what}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn is_current(location: &Location, folder: &Folder) -> bool {
    location.state().state == IndexState::Ready
        && known(&location.store) == on_disk(&folder.files())
}

#[test]
fn a_folder_is_read_followed_and_remembered() {
    let folder = Folder::new();
    folder.write("项目/报告.docx");
    folder.write("项目/图片/封面.png");
    folder.write("a.txt");
    let location = Location::start(folder.setup()).unwrap();
    wait_for("first reading", || is_current(&location, &folder));
    assert_eq!(location.state().items, 5);

    folder.write("项目/新建/b.txt");
    fs::write(folder.files().join("a.txt"), "longer text").unwrap();
    insist(|| fs::remove_file(folder.files().join("项目/报告.docx")));
    wait_for("changes", || is_current(&location, &folder));
    insist(|| fs::rename(folder.files().join("项目"), folder.files().join("Project")));
    wait_for("another name", || is_current(&location, &folder));
    insist(|| fs::remove_dir_all(folder.files().join("Project")));
    wait_for("less", || is_current(&location, &folder));
    drop(location);

    // While the application does not run.
    folder.write("later/c.txt");
    let setup = folder.setup();
    let saved = read(&last_saved(&setup.file)).unwrap();
    assert_eq!(saved.len(), 1);
    let location = Location::start(setup).unwrap();
    wait_for("changes before the start", || {
        is_current(&location, &folder)
    });
}

#[test]
fn excluded_folders_are_nowhere() {
    let folder = Folder::new();
    folder.write("公开/a.txt");
    folder.write("私人/b.txt");
    folder.write("公开/私人/c.txt");
    let mut setup = folder.setup();
    let private = join(&setup.path, "私人");
    setup.excluded = Excluded(vec![private.clone()]);
    let location = Location::start(setup).unwrap();
    let names = |location: &Location| known(&location.store).join("\n");
    wait_for("reading", || location.state().state == IndexState::Ready);
    assert_eq!(location.state().items, 4, "{}", names(&location));
    // Also not when something happens there.
    folder.write("私人/d.txt");
    folder.write("公开/e.txt");
    wait_for("changes", || names(&location).contains("e.txt"));
    assert!(!names(&location).contains("d.txt"));

    let excluded = Excluded(vec![private.clone()]);
    assert!(excluded.contains(&private) && excluded.contains(&join(&private, "x")));
    assert!(!excluded.contains(&format!("{private}2")));
}

#[test]
fn a_folder_that_is_gone_keeps_its_names_and_comes_back() {
    let folder = Folder::new();
    folder.write("a/b.txt");
    let location = Location::start(folder.setup()).unwrap();
    wait_for("reading", || is_current(&location, &folder));
    let away = folder.0.join("away");
    insist(|| fs::rename(folder.files(), &away));
    wait_for("offline", || location.state().state == IndexState::Offline);
    assert_eq!(known(&location.store).len(), 2);
    insist(|| fs::rename(&away, folder.files()));
    folder.write("a/c.txt");
    wait_for("online", || is_current(&location, &folder));
}

/// The news about it can arrive before it is noticed that the whole folder is gone.
#[test]
fn changes_in_a_folder_that_is_gone_remove_nothing() {
    let folder = Folder::new();
    folder.write("a/b.txt");
    let mut worker = worker(folder.setup());
    assert_eq!(worker.read(), Step::Follow);
    worker.watch = None;
    let before = known(&worker.store);
    let (id, path) = (worker.find("a").unwrap(), join(&worker.setup.path, "a"));
    let jobs = || vec![Job::new(id, path.clone(), true)];
    let away = folder.0.join("away");
    insist(|| fs::rename(folder.files(), &away));
    for another in [false, true] {
        if another {
            fs::create_dir(folder.files()).unwrap();
        }
        let change = Change::Touched("a".into());
        assert!(worker.look_at(&[change], None).is_empty());
        assert_eq!(known(&worker.store), before);
        assert_eq!(worker.read_again(jobs()).next, None);
        assert_eq!(known(&worker.store), before);
    }
    // When it is still there, they do.
    fs::remove_dir(folder.files()).unwrap();
    insist(|| fs::rename(&away, folder.files()));
    fs::remove_file(folder.files().join("a/b.txt")).unwrap();
    worker.read_again(jobs());
    assert_eq!(known(&worker.store), ["a None"]);
}

#[test]
fn a_pause_reads_nothing_and_a_rebuild_ends_it() {
    let folder = Folder::new();
    folder.write("a.txt");
    let setup = Setup {
        paused: true,
        ..folder.setup()
    };
    let location = Location::start(setup).unwrap();
    wait_for("pause", || location.state().state == IndexState::Paused);
    assert_eq!(location.state().items, 0);
    location.pause(false);
    wait_for("reading", || is_current(&location, &folder));
    location.pause(true);
    // Read already, so it stays ready.
    std::thread::sleep(Duration::from_millis(100));
    folder.write("b.txt");
    std::thread::sleep(Duration::from_millis(150));
    assert_eq!(location.state().state, IndexState::Ready);
    assert_eq!(known(&location.store).len(), 1);
    location.rebuild();
    wait_for("rebuild", || is_current(&location, &folder));
}

#[test]
fn a_damaged_file_is_not_used() {
    let folder = Folder::new();
    folder.write("a.txt");
    let file = folder.setup().file;
    let location = Location::start(folder.setup()).unwrap();
    wait_for("reading", || is_current(&location, &folder));
    drop(location);
    let good = last_saved(&file);
    for at in 0..good.len() {
        let mut bytes = good.clone();
        bytes[at] ^= 1;
        assert!(read(&bytes).is_err(), "{at}");
        assert!(read(&good[..at]).is_err(), "{at}");
    }
    for (_, path) in saved(&file) {
        fs::write(path, &good[1..]).unwrap();
    }
    let location = Location::start(folder.setup()).unwrap();
    wait_for("reading again", || is_current(&location, &folder));
}

/// Starts with files in the folder of the index, and gives the names that are known at once.
fn names_after_start(folder: &Folder) -> Vec<String> {
    let mut worker = worker(folder.setup());
    worker.setup.paused = true;
    worker.begin();
    known(&worker.store)
}

#[test]
fn a_file_replaces_the_one_before_only_when_it_is_complete() {
    let folder = Folder::new();
    folder.write("a.txt");
    let file = folder.setup().file;
    let mut worker = worker(folder.setup());
    assert_eq!(worker.read(), Step::Follow);
    let first = saved(&file);
    assert_eq!(first.len(), 1);
    let before = fs::read(&first[0].1).unwrap();

    folder.write("b.txt");
    assert_eq!(worker.apply(vec![Change::Touched("b.txt".into())]), None);
    worker.save();
    let second = saved(&file);
    assert_eq!(second.len(), 1);
    assert!(second[0].0 > first[0].0);
    // It is read in the file from then on.
    assert_eq!(worker.write().bytes(), 0);
    assert_eq!(known(&worker.store), on_disk(&folder.files()));
    drop(worker);

    // The application ended while a file was written.
    fs::write(file.with_extension("new"), &before[..50]).unwrap();
    fs::write(file.with_extension("part1"), &before).unwrap();
    assert_eq!(names_after_start(&folder).len(), 2);
    let files = fs::read_dir(file.parent().unwrap()).unwrap();
    assert_eq!(files.count(), 1);
    // Both files are there, and the latest one is damaged.
    let mut damaged = fs::read(&second[0].1).unwrap();
    damaged[100] ^= 1;
    fs::write(&second[0].1, damaged).unwrap();
    fs::write(&first[0].1, before).unwrap();
    assert_eq!(names_after_start(&folder), ["a.txt Some(4)"]);
}

#[test]
fn a_file_that_could_not_be_read_while_it_was_in_use_is_not_used_again() {
    let folder = Folder::new();
    folder.write("a.txt");
    let file = folder.setup().file;
    let mut worker = worker(folder.setup());
    assert_eq!(worker.read(), Step::Follow);
    drop(worker);
    let (_, path) = saved(&file).swap_remove(0);
    fs::write(map::failure(&path), "").unwrap();
    assert_eq!(names_after_start(&folder), [""; 0]);
    assert_eq!(fs::read_dir(file.parent().unwrap()).unwrap().count(), 0);
    // Then everything is read again, into another file.
    let location = Location::start(folder.setup()).unwrap();
    wait_for("reading", || is_current(&location, &folder));
}

#[test]
fn saving_is_not_tried_again_and_again() {
    let folder = Folder::new();
    many(&folder, "a");
    let mut worker = worker(folder.setup());
    assert_eq!(worker.read(), Step::Follow);
    fs::create_dir(worker.unfinished("new")).unwrap();
    let failed = worker.failed_at;
    worker.keep_small_when(true, true);
    assert!(failed.is_none() && worker.failed_at.is_some());
    let first = worker.failed_at;
    worker.keep_small_when(true, true);
    assert_eq!(worker.failed_at, first);
}

#[test]
fn a_large_folder_is_written_in_parts_while_it_is_read() {
    let folder = Folder::new();
    for name in ["a", "b/c", "d", "e/f/g"] {
        many(&folder, name);
    }
    let mut worker = worker(folder.setup());
    worker.excluded = worker.setup.excluded.clone();
    let root = Job::new(ROOT, worker.setup.path.clone(), true);
    let effort = Effort {
        threads: 1,
        quiet: None,
    };
    let (outcome, _) = worker.crawl(vec![root], effort, true);
    assert!(worker.write().mapped() > 0);
    assert_eq!(worker.finish(outcome), Step::Follow);
    assert_eq!(known(&worker.store), on_disk(&folder.files()));
    // Not for good: the parts are gone once everything is saved.
    assert!(saved(&worker.setup.file).is_empty());
    worker.save();
    let files = fs::read_dir(folder.0.join("index")).unwrap();
    assert_eq!(files.count(), 1);
    assert_eq!(known(&worker.store), on_disk(&folder.files()));
}

#[test]
fn names_are_kept_when_they_cannot_be_saved() {
    let folder = Folder::new();
    folder.write("a.txt");
    // A file where the folder should be.
    fs::write(folder.0.join("index"), "").unwrap();
    let mut worker = worker(folder.setup());
    assert_eq!(worker.read(), Step::Follow);
    worker.save();
    assert!(worker.keep_small_at_first().is_ok());
    assert_eq!(known(&worker.store), on_disk(&folder.files()));
}

/// The files in the folder of the index.
fn index_files(folder: &Folder) -> Vec<PathBuf> {
    let files = fs::read_dir(folder.0.join("index")).unwrap();
    files.map(|file| file.unwrap().path()).collect()
}

fn has_name(file: &Path, name: &str) -> bool {
    let bytes = fs::read(file).unwrap();
    bytes
        .windows(name.len())
        .any(|part| part == name.as_bytes())
}

#[test]
fn names_that_were_excluded_are_in_no_file() {
    let folder = Folder::new();
    folder.write("a.txt");
    folder.write("private/secret.txt");
    // Whether the first file after the choice can be written, and the application ends then.
    for (fails, starts) in [(false, false), (false, true), (true, false), (true, true)] {
        let mut old = worker(folder.setup());
        assert_eq!(old.read(), Step::Follow);
        old.save();
        assert!(has_name(&saved(&old.setup.file)[0].1, "secret"));
        let exclude = |worker: &mut Worker| {
            let private = join(&worker.setup.path, "private");
            worker.setup.excluded = Excluded(vec![private]);
        };
        let mut worker = if starts {
            drop(old);
            worker(folder.setup())
        } else {
            old
        };
        exclude(&mut worker);
        let blocked = worker.unfinished("new");
        if fails {
            fs::create_dir(&blocked).unwrap();
        }
        if starts {
            // What is left behind is removed, but not a folder.
            assert!(worker.load());
        } else {
            assert!(worker.choose());
        }
        assert_eq!(known(&worker.store), ["a.txt Some(4)"]);
        if fails {
            assert!(has_name(&saved(&worker.setup.file)[0].1, "secret"));
            fs::remove_dir(&blocked).unwrap();
            assert_eq!(worker.read(), Step::Follow);
        }
        let files = index_files(&folder);
        assert_eq!(files.len(), 1, "{files:?}");
        assert!(!has_name(&files[0], "secret"), "{fails} {starts}");
        drop(worker);
        fs::remove_file(&files[0]).unwrap();
    }
}

#[test]
fn a_folder_that_became_a_file_takes_its_contents_along_when_the_application_ends() {
    let folder = Folder::new();
    folder.write("a/b/c.txt");
    let mut worker = worker(folder.setup());
    assert_eq!(worker.read(), Step::Follow);
    fs::remove_dir_all(folder.files().join("a")).unwrap();
    folder.write("a");
    let item = disk::read_item(&join(&worker.setup.path, "a"), "a", &mut Name::default());
    // As when reading is stopped in the middle.
    worker.write().put(ROOT, &item.unwrap());
    worker.unsaved = true;
    worker.save();
    let store = read(&last_saved(&worker.setup.file)).unwrap();
    assert_eq!(store.len(), 1);
    assert!(
        (1..store.slots())
            .filter(|&id| !store.is_gone(id))
            .eq([store.find(&join(store.root(), "a")).unwrap()])
    );
}

#[test]
fn only_much_that_has_changed_is_saved_at_once() {
    let folder = Folder::new();
    many(&folder, "a");
    let mut worker = worker(folder.setup());
    assert_eq!(worker.read(), Step::Follow);
    let first = saved(&worker.setup.file);
    folder.write("a/one more.txt");
    assert_eq!(
        worker.apply(vec![Change::Touched(join("a", "one more.txt"))]),
        None
    );
    assert_eq!(saved(&worker.setup.file), first);
    for number in 0..12 {
        let name = format!("b{number}");
        let mut changes = many(&folder, &name);
        changes.push(Change::Touched(name));
        assert_eq!(worker.apply(changes), None);
    }
    let later = saved(&worker.setup.file);
    assert!(later.len() == 1 && later[0].0 > first[0].0);
    assert!(!is_large(&worker.write()));
    assert_eq!(known(&worker.store), on_disk(&folder.files()));
}

#[test]
fn files_belong_to_a_location_whatever_their_ending_is() {
    let folder = Folder::new();
    let setup = folder.setup();
    let index = folder.0.join("index");
    fs::create_dir(&index).unwrap();
    let ours = [
        "files.names",
        "files.2.names",
        "files.10.names",
        "files.9.names",
        "files.new",
        "files.3.new",
        "files.3.part1",
        "files.3.part2",
        "files.2.names.failed",
        "files.10.part1.failed",
    ];
    let others = [
        "other.names",
        "other.1.part1",
        "other.2.new",
        "locations.json",
        "locations.new",
        "files.txt",
    ];
    for name in ours.iter().chain(&others) {
        fs::write(index.join(name), "").unwrap();
        let owner = owner(&index.join(name));
        assert_eq!(
            owner == Some(setup.file.clone()),
            ours.contains(name),
            "{name}"
        );
    }
    let numbers: Vec<u64> = saved(&setup.file)
        .iter()
        .map(|(number, _)| *number)
        .collect();
    assert_eq!(numbers, [10, 9, 2]);
    // None of them can be used.
    let mut worker = worker(setup);
    assert!(worker.load());
    let mut left: Vec<PathBuf> = index_files(&folder);
    left.retain(|path| !others.iter().any(|name| path.ends_with(name)));
    left.sort();
    // The next one gets a higher number than those that could not be opened. Another one could not
    // be read while it was in use.
    assert_eq!(
        left,
        [index.join("files.10.names"), index.join("files.9.names")]
    );
}

#[test]
fn a_marker_stays_as_long_as_its_file() {
    let folder = Folder::new();
    folder.write("a.txt");
    let mut worker = worker(folder.setup());
    assert_eq!(worker.read(), Step::Follow);
    // A folder that has something in it cannot be removed as a file.
    let stuck = worker.setup.file.with_extension("9.names");
    fs::create_dir(&stuck).unwrap();
    fs::write(map::failure(&stuck), "").unwrap();
    assert_eq!(names_after_start(&folder), ["a.txt Some(4)"]);
    assert!(map::failure(&stuck).exists());
    fs::remove_dir(&stuck).unwrap();
    assert_eq!(names_after_start(&folder), ["a.txt Some(4)"]);
    assert!(!map::failure(&stuck).exists());
}

/// Two threads can be at work for a moment when the first one did not end in time.
#[test]
fn threads_do_not_use_the_files_of_each_other() {
    let folder = Folder::new();
    folder.write("a.txt");
    let (mut old, mut new) = (worker(folder.setup()), worker(folder.setup()));
    for ending in ["new", "part1", "part2"] {
        assert_ne!(old.unfinished(ending), new.unfinished(ending));
    }
    assert_eq!(old.read(), Step::Follow);
    assert_eq!(new.read(), Step::Follow);
    let path = old.write_file(false).unwrap().unwrap();
    assert!(new.save_to_file(false).unwrap());
    let last = saved(&new.setup.file)[0].clone();
    // What the old one does after it has written its file.
    fs::copy(&last.1, &path).unwrap();
    old.use_file(&path).unwrap();
    old.remove_older(&path);
    assert_eq!(saved(&new.setup.file)[0], last);
}

#[test]
fn nothing_unfinished_is_left_when_it_cannot_be_used() {
    let folder = Folder::new();
    folder.write("a.txt");
    let mut worker = worker(folder.setup());
    assert_eq!(worker.read(), Step::Follow);
    let files = index_files(&folder);
    worker.abandoned.store(true, Ordering::Relaxed);
    assert!(!worker.save_to_file(false).unwrap());
    assert_eq!(index_files(&folder), files);
}

/// While the application was closed, a file was replaced by a folder with the same name, and the
/// first news is about what is in it.
#[test]
fn nothing_is_put_below_a_file() {
    let folder = Folder::new();
    folder.write("d");
    let mut worker = worker(folder.setup());
    assert_eq!(worker.read(), Step::Follow);
    // Nothing else is heard of.
    worker.watch = None;
    fs::remove_file(folder.files().join("d")).unwrap();
    folder.write("d/x.txt");
    folder.write("y.txt");
    let inner = join("d", "x.txt");
    assert!(
        worker
            .look_at(&[Change::Touched(inner.clone())], None)
            .is_empty()
    );
    assert!(worker.find(&inner).is_none());
    worker.apply(vec![Change::Touched("y.txt".into())]);
    fs::rename(folder.files().join("y.txt"), folder.files().join("d/y.txt")).unwrap();
    worker.rename("y.txt", &join("d", "y.txt"));
    assert!(worker.find("y.txt").is_some());
    assert_eq!(worker.read(), Step::Follow);
    assert_eq!(known(&worker.store), on_disk(&folder.files()));
}

/// The same random numbers each time.
struct Random(u64);

impl Random {
    fn below(&mut self, end: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 20) as usize % end
    }
}

/// One that nobody has started.
fn worker(setup: Setup) -> Worker {
    let (sender, messages) = channel();
    Worker {
        store: Arc::new(RwLock::new(Store::new(&setup.path))),
        state: Arc::new(Mutex::new(State::new())),
        excluded: Excluded::default(),
        setup,
        messages,
        sender,
        watch: None,
        complete: false,
        rebuilding: false,
        identity: None,
        abandoned: Arc::default(),
        number: next_number(),
        unsaved: false,
        clean: false,
        saved_at: Instant::now(),
        failed_at: None,
        told_at: None,
        check_at: None,
        read_at: None,
    }
}

#[test]
fn the_state_tells_what_is_being_read() {
    let folder = Folder::new();
    folder.write("a.txt");
    let mut worker = worker(folder.setup());
    let mut tell = |complete, rebuilding| {
        (worker.complete, worker.rebuilding) = (complete, rebuilding);
        worker.tell_reading(&Progress::default());
        lock(&worker.state).state
    };
    assert_eq!(tell(false, false), IndexState::Building);
    assert_eq!(tell(true, false), IndexState::Updating);
    assert_eq!(tell(true, true), IndexState::Rebuilding);
    assert_eq!(worker.read(), Step::Follow);
    assert!(!worker.rebuilding);
}

#[test]
fn reading_goes_on_after_the_watch_has_failed() {
    let folder = Folder::new();
    folder.write("a.txt");
    for change in [Change::Lost, Change::Ended] {
        let mut worker = worker(folder.setup());
        // As if changes were reported.
        worker.setup.times.check = Duration::from_secs(3600);
        worker.sender.send(Message::Change(change.clone())).unwrap();
        assert_eq!(worker.read(), Step::Follow);
        let again = worker.check_at.unwrap() - Instant::now();
        assert!(again <= worker.setup.times.retry, "{change:?}");
    }
}

#[test]
fn reading_what_has_changed_can_be_interrupted() {
    let folder = Folder::new();
    folder.write("new/a.txt");
    let mut worker = worker(folder.setup());
    for (message, step) in [
        (Message::Stop, Step::Stop),
        (Message::Pause(true), Step::Paused),
        (Message::Rebuild, Step::Rebuild),
    ] {
        *worker.write() = Store::new(&worker.setup.path);
        worker.sender.send(message).unwrap();
        let changes = vec![Change::Touched("new".into())];
        assert_eq!(worker.apply(changes), Some(step));
    }
}

/// So many files of a folder that changes to it are looked at in several parts.
fn many(folder: &Folder, name: &str) -> Vec<Change> {
    let paths = (0..PART + 50).map(|number| join(name, &format!("{number}.txt")));
    paths
        .map(|path| {
            folder.write(&path);
            Change::Touched(path)
        })
        .collect()
}

#[test]
fn a_folder_that_moves_after_much_has_changed_in_it_is_read_where_it_is_now() {
    let folder = Folder::new();
    folder.write("current/new.txt");
    folder.write("previous/old.txt");
    let mut worker = worker(folder.setup());
    assert_eq!(worker.read(), Step::Follow);
    let mut changes = many(&folder, "current");
    for (from, to) in [
        ("current", "other"),
        ("previous", "current"),
        ("other", "previous"),
    ] {
        insist(|| fs::rename(folder.files().join(from), folder.files().join(to)));
        let (from, to) = (from.into(), to.into());
        changes.push(Change::Renamed { from, to });
    }
    assert_eq!(worker.apply(changes), None);
    assert_eq!(known(&worker.store), on_disk(&folder.files()));
}

#[test]
fn what_changes_while_changes_are_looked_at_is_not_forgotten() {
    let folder = Folder::new();
    folder.write("new/a.txt");
    let mut worker = worker(folder.setup());
    worker.complete = true;
    // Once before the new folder is read, and once meanwhile.
    folder.write("before.txt");
    let touched = |name: &str| Message::Change(Change::Touched(name.into()));
    worker.sender.send(touched("before.txt")).unwrap();
    let (sender, path) = (worker.sender.clone(), folder.files().join("meanwhile.txt"));
    worker.setup.quiet_for = Box::new(move || {
        if !path.exists() {
            fs::write(&path, "text").unwrap();
            sender.send(touched("meanwhile.txt")).unwrap();
            sender.send(Message::Change(Change::Lost)).unwrap();
        }
        Duration::MAX
    });
    assert_eq!(worker.apply(vec![Change::Touched("new".into())]), None);
    assert_eq!(known(&worker.store), on_disk(&folder.files()));
    // What Windows could not report is found by reading everything.
    assert!(worker.check_at.is_some());
}

#[test]
fn many_changes_can_be_left_for_something_else() {
    let folder = Folder::new();
    let mut worker = worker(folder.setup());
    let mut changes = many(&folder, "new");
    folder.write("last.txt");
    changes.push(Change::Touched("last.txt".into()));
    worker.sender.send(Message::Stop).unwrap();
    assert_eq!(worker.apply(changes.clone()), Some(Step::Stop));
    assert!(worker.find("last.txt").is_none());
    assert_eq!(worker.apply(changes), None);
    assert!(worker.find("last.txt").is_some());
}

#[test]
fn a_file_can_take_the_place_of_a_folder() {
    let folder = Folder::new();
    folder.write("item/a.txt");
    let mut worker = worker(folder.setup());
    assert_eq!(worker.read(), Step::Follow);
    insist(|| fs::remove_dir_all(folder.files().join("item")));
    folder.write("item");
    let inner = Change::Touched(join("item", "a.txt"));
    assert_eq!(worker.apply(vec![inner]), None);
    assert!(worker.find(&join("item", "a.txt")).is_none());
}

#[test]
fn searches_are_let_in_while_much_is_entered() {
    let folder = Folder::new();
    let store = RwLock::new(Store::new(&folder.setup().path));
    let entered = AtomicBool::new(false);
    std::thread::scope(|scope| {
        let mut writing = crate::crawl::Writing::new(&store);
        writing.store();
        scope.spawn(|| {
            drop(store.read().unwrap());
            entered.store(true, Ordering::Relaxed);
        });
        let began = Instant::now();
        while !entered.load(Ordering::Relaxed) {
            assert!(began.elapsed() < Duration::from_secs(5));
            writing.store();
        }
    });
}

#[test]
fn removed_names_give_their_memory_back() {
    let folder = Folder::new();
    folder.write("a.txt");
    let mut worker = worker(folder.setup());
    assert_eq!(worker.read(), Step::Follow);
    let mut found = disk::Found {
        name: "gone".into(),
        fingerprint: Name::new("gone").fingerprint(),
        folder: true,
        flags: 0,
        size: 0,
        modified_ms: None,
    };
    let gone = worker.write().put(ROOT, &found).id;
    found.folder = false;
    for number in 0..12_000 {
        found.name = number.to_string();
        worker.write().put(gone, &found);
    }
    assert_eq!(worker.apply(vec![Change::Gone("gone".into())]), None);
    assert_eq!(worker.write().slots(), 2);
    assert_eq!(known(&worker.store), on_disk(&folder.files()));
}

#[test]
fn another_folder_can_take_the_place_of_the_first() {
    let folder = Folder::new();
    folder.write("a.txt");
    let location = Location::start(folder.setup()).unwrap();
    wait_for("reading", || is_current(&location, &folder));
    insist(|| fs::rename(folder.files(), folder.0.join("away")));
    folder.write("b.txt");
    wait_for("the other folder", || is_current(&location, &folder));
    // And it is that one that is followed.
    folder.write("c.txt");
    wait_for("a change in it", || is_current(&location, &folder));
}

#[test]
fn names_are_saved_now_and_then() {
    let folder = Folder::new();
    folder.write("a.txt");
    let mut setup = folder.setup();
    setup.times.save = Duration::from_millis(50);
    let file = setup.file.clone();
    let location = Location::start(setup).unwrap();
    wait_for("reading", || is_current(&location, &folder));
    folder.write("b.txt");
    // It can be replaced at any time.
    let last = || {
        let (_, path) = saved(&file).into_iter().next()?;
        read(&fs::read(path).ok()?).ok()
    };
    wait_for("saving", || last().is_some_and(|store| store.len() == 2));
}

#[test]
fn names_of_excluded_folders_leave_the_file_at_once() {
    let folder = Folder::new();
    folder.write("公开/a.txt");
    folder.write("私人/secret.txt");
    let mut setup = folder.setup();
    let file = setup.file.clone();
    let location = Location::start(folder.setup()).unwrap();
    wait_for("reading", || is_current(&location, &folder));
    drop(location);
    let has_secret = || {
        // In no file at all.
        let files = fs::read_dir(file.parent().unwrap()).unwrap();
        let mut files = files.map(|file| fs::read(file.unwrap().path()).unwrap());
        files.any(|bytes| bytes.windows(6).any(|part| part == b"secret"))
    };
    assert!(has_secret());
    setup.excluded = Excluded(vec![join(&setup.path, "私人")]);
    setup.paused = true;
    let location = Location::start(setup).unwrap();
    wait_for("loading", || location.state().state == IndexState::Ready);
    assert!(!has_secret());
}

#[test]
fn a_folder_that_is_no_longer_excluded_is_missing_until_it_is_read() {
    let folder = Folder::new();
    folder.write("公开/a.txt");
    folder.write("私人/b.txt");
    let mut setup = folder.setup();
    setup.excluded = Excluded(vec![join(&setup.path, "私人")]);
    let location = Location::start(setup).unwrap();
    wait_for("reading", || location.state().updated_ms.is_some());
    assert_eq!(location.state().items, 2);
    drop(location);
    let mut setup = folder.setup();
    setup.paused = true;
    let location = Location::start(setup).unwrap();
    wait_for("loading", || location.state().items == 2);
    assert!(location.source().is_incomplete());
    location.pause(false);
    wait_for("reading", || is_current(&location, &folder));
    assert!(!location.source().is_incomplete());
}

#[test]
fn a_location_that_is_excluded_is_empty_and_has_no_names_in_its_file() {
    let folder = Folder::new();
    folder.write("a.txt");
    let location = Location::start(folder.setup()).unwrap();
    wait_for("reading", || is_current(&location, &folder));
    drop(location);
    let mut setup = folder.setup();
    setup.excluded = Excluded(vec![setup.path.clone()]);
    let file = setup.file.clone();
    let location = Location::start(setup).unwrap();
    wait_for("the answer", || location.state().state == IndexState::Ready);
    assert_eq!(location.state().items, 0);
    assert!(read(&last_saved(&file)).unwrap().len() == 0);
}

#[test]
fn what_was_excluded_stays_missing_until_it_was_read() {
    let folder = Folder::new();
    folder.write("公开/a.txt");
    folder.write("私人/b.txt");
    drop({
        let location = Location::start(folder.setup()).unwrap();
        wait_for("reading", || is_current(&location, &folder));
        location
    });
    let paused = |excluded: Vec<String>| {
        let mut setup = folder.setup();
        setup.excluded = Excluded(excluded);
        setup.paused = true;
        let location = Location::start(setup).unwrap();
        wait_for("the pause", || {
            matches!(
                location.state().state,
                IndexState::Ready | IndexState::Paused
            )
        });
        location
    };
    let path = folder.setup().path;
    // Nothing is read in between.
    for excluded in [join(&path, "私人"), path.clone()] {
        drop(paused(vec![excluded.clone()]));
        for _ in 0..2 {
            let location = paused(vec![]);
            assert!(location.source().is_incomplete(), "{excluded}");
        }
    }
    let location = paused(vec![]);
    location.pause(false);
    wait_for("reading", || is_current(&location, &folder));
    drop(location);
    // One after the other: what was left out first is still missing.
    let (public, private) = (join(&path, "公开"), join(&path, "私人"));
    let mut setup = folder.setup();
    setup.excluded = Excluded(vec![private.clone()]);
    let location = Location::start(setup).unwrap();
    wait_for("reading", || location.state().updated_ms.is_some());
    drop(location);
    for excluded in [&public, &public, &private] {
        let location = paused(vec![excluded.clone()]);
        assert!(location.source().is_incomplete(), "{excluded}");
        assert_eq!(location.state().items, 0);
    }
}

/// The file is read as it is after the next start.
#[test]
fn a_file_that_is_saved_before_everything_was_read_is_incomplete() {
    let folder = Folder::new();
    folder.write("公开/a.txt");
    folder.write("私人/b.txt");
    let mut worker = worker(folder.setup());
    assert_eq!(worker.read(), Step::Follow);
    let path = worker.setup.path.clone();
    let (public, private) = (join(&path, "公开"), join(&path, "私人"));
    let saved = || read(&last_saved(&folder.setup().file)).unwrap();
    let is_complete_after_start = |excluded: &str| {
        let mut worker = self::worker(folder.setup());
        worker.setup.excluded = Excluded(vec![excluded.to_owned()]);
        assert!(worker.load());
        worker.complete
    };
    // As if the reading had been interrupted.
    worker.complete = false;
    worker.write().chosen = None;
    worker.setup.excluded = Excluded(vec![private.clone()]);
    assert!(worker.choose());
    assert_eq!(saved().chosen, None);
    assert!(!is_complete_after_start(&private));
    // With everything read, only what was left out is missing.
    assert_eq!(worker.read(), Step::Follow);
    worker.save();
    assert_eq!(saved().chosen, Some(vec![private.clone()]));
    assert!(is_complete_after_start(&private));
    // Saves the file again, now without the other folder.
    assert!(!is_complete_after_start(&public));
    assert_eq!(saved().chosen, None);
    assert_eq!(saved().len(), 0);
    assert!(!is_complete_after_start(&private));
}

#[test]
fn a_folder_that_comes_back_while_everything_is_read_has_only_its_new_items() {
    let folder = Folder::new();
    folder.write("dist/old.txt");
    folder.write("dist/sub/older.txt");
    let mut worker = worker(folder.setup());
    assert_eq!(worker.read(), Step::Follow);
    // While nothing is followed.
    insist(|| fs::remove_dir_all(folder.files().join("dist")));
    // The folder above has been read by then.
    let (sender, store) = (worker.sender.clone(), worker.store.clone());
    let (files, told) = (folder.files(), AtomicBool::new(false));
    folder.write("last/a.txt");
    worker.setup.times.gather = Duration::ZERO;
    worker.setup.quiet_for = Box::new(move || {
        let store = store.read().unwrap();
        let read = store.child(ROOT, "last").is_some();
        if read && !told.swap(true, Ordering::Relaxed) {
            fs::create_dir(files.join("dist")).unwrap();
            fs::write(files.join("dist").join("new.txt"), "text").unwrap();
            let change = Change::Touched("dist".into());
            sender.send(Message::Change(change)).unwrap();
        }
        Duration::MAX
    });
    assert_eq!(worker.read(), Step::Follow);
    assert_eq!(known(&worker.store), on_disk(&folder.files()));
}

#[cfg(unix)]
#[test]
fn a_link_that_leads_somewhere_else_is_noticed_also_during_a_pause() {
    use std::os::unix::fs::symlink;
    let folder = Folder::new();
    folder.write("one/a.txt");
    folder.write("two/b.txt");
    let link = folder.0.join("link");
    symlink(folder.files().join("one"), &link).unwrap();
    let setup = |paused| {
        let mut setup = folder.setup();
        setup.excluded = Excluded(vec![link.to_str().unwrap().to_owned()]);
        setup.paused = paused;
        setup
    };
    let location = Location::start(setup(false)).unwrap();
    wait_for("reading", || location.state().updated_ms.is_some());
    assert_eq!(known(&location.store), ["two None", "two/b.txt Some(4)"]);
    drop(location);
    fs::remove_file(&link).unwrap();
    symlink(folder.files().join("two"), &link).unwrap();
    let location = Location::start(setup(true)).unwrap();
    wait_for("the pause", || location.state().state == IndexState::Paused);
    assert_eq!(known(&location.store), Vec::<String>::new());
    assert!(location.source().is_incomplete());
    location.pause(false);
    wait_for("reading", || location.state().updated_ms.is_some());
    assert_eq!(known(&location.store), ["one None", "one/a.txt Some(4)"]);
}

#[cfg(unix)]
#[test]
fn a_location_whose_exclusion_ends_is_incomplete_and_stays_paused() {
    use std::os::unix::fs::symlink;
    let folder = Folder::new();
    folder.write("a.txt");
    fs::create_dir(folder.0.join("other")).unwrap();
    let link = folder.0.join("link");
    symlink(folder.files(), &link).unwrap();
    let mut setup = folder.setup();
    setup.excluded = Excluded(vec![link.to_str().unwrap().to_owned()]);
    let location = Location::start(setup).unwrap();
    wait_for("the answer", || location.state().state == IndexState::Ready);
    location.pause(true);
    fs::remove_file(&link).unwrap();
    symlink(folder.0.join("other"), &link).unwrap();
    wait_for("the pause", || location.state().state == IndexState::Paused);
    assert!(location.source().is_incomplete());
    assert_eq!(location.state().items, 0);
    location.pause(false);
    wait_for("reading", || is_current(&location, &folder));
}

#[test]
fn with_the_same_choice_nothing_else_is_looked_up_before_searches() {
    let folder = Folder::new();
    folder.write("公开/a.txt");
    folder.write("私人/b.txt");
    let setup = || {
        let mut setup = folder.setup();
        setup.excluded = Excluded(vec![join(&setup.path, "私人")]);
        setup
    };
    let mut first = worker(setup());
    assert_eq!(first.read(), Step::Follow);
    first.save();
    let mut second = worker(setup());
    assert!(second.load());
    assert!(second.complete && second.excluded.0.is_empty());
    assert_eq!(second.write().len(), 2);
    // With another one it is.
    let mut third = worker(folder.setup());
    third.setup.excluded = Excluded(vec![join(&third.setup.path, "公开")]);
    assert!(third.load());
    assert!(!third.complete);
    assert_eq!(third.write().len(), 0);
}

#[test]
fn the_first_moments_belong_to_the_user_but_not_for_ever() {
    let folder = Folder::new();
    let begin = |busy, message| {
        let mut setup = folder.setup();
        setup.delay = Duration::from_millis(200);
        setup.quiet_for = Box::new(move || if busy { Duration::ZERO } else { Duration::MAX });
        let mut worker = worker(setup);
        if let Some(message) = message {
            worker.sender.send(message).unwrap();
        }
        let began = Instant::now();
        (worker.begin(), began.elapsed().as_millis() / 200)
    };
    assert!(matches!(begin(false, None), (Step::Read, 1..5)));
    assert!(matches!(begin(true, None), (Step::Read, 5..)));
    let stopped = begin(true, Some(Message::Stop));
    assert!(matches!(stopped, (Step::Stop, 0..5)), "{stopped:?}");
    let paused = begin(true, Some(Message::Pause(true)));
    assert!(matches!(paused, (Step::Paused, 0..5)), "{paused:?}");
}

#[test]
fn the_user_goes_first() {
    let share = (processors() / 4).max(1);
    let mut pace = Pace::default();
    assert_eq!(pace.readers(Duration::from_secs(1), None), share);
    assert_eq!(pace.readers(Duration::ZERO, None), 0);
    assert_eq!(pace.readers(Duration::from_millis(100), None), 0);
    // Who never pauses gets an index as well.
    pace.waiting = Instant::now().checked_sub(Duration::from_secs(4));
    assert_eq!(pace.readers(Duration::ZERO, None), 1);
    // Also when there are short breaks, in which more is read.
    assert_eq!(pace.readers(Duration::from_millis(400), None), share);
    assert_eq!(pace.readers(Duration::ZERO, None), 1);
    assert_eq!(pace.readers(Duration::from_secs(1), None), share);
    assert_eq!(pace.readers(Duration::ZERO, None), 0);
    pace.waiting = None;
    // Scrolling sends no request.
    let quiet = Duration::from_secs(1);
    assert_eq!(pace.readers(quiet, Some(Duration::ZERO)), 0);
    assert_eq!(pace.readers(quiet, Some(quiet)), share);
    assert_eq!(pace.readers(Duration::ZERO, Some(quiet)), 0);
    pace.battery = Some((true, Instant::now()));
    assert_eq!(pace.readers(Duration::from_secs(1), None), 1);
}

/// Otherwise a computer with few processors shows late frames while everything is read.
#[test]
fn who_never_pauses_shares_little_with_the_index() {
    let mut pace = Pace::default();
    let mut used = 0;
    for waited in (3000..7000).step_by(20) {
        pace.waiting = Instant::now().checked_sub(Duration::from_millis(waited));
        used += pace.readers(Duration::ZERO, None);
    }
    // A quarter of 200, and a little more or less because time goes on.
    assert!((40..60).contains(&used), "{used}");
}

#[test]
fn other_applications_go_first() {
    let quiet = Duration::from_secs(1);
    let mut pace = Pace::default();
    let mut now = Instant::now();
    let mut work = Work::default();
    // Four processors: half of one is an eighth of all.
    let mut pass = |pace: &mut Pace, ms: u64, others: u64| {
        now += Duration::from_millis(ms);
        work.possible += Duration::from_millis(ms * 4);
        work.others += Duration::from_millis(others);
        pace.look(now, || Some(work));
        pace.others.is_some_and(|at| at == now)
    };
    assert!(!pass(&mut pace, 0, 5000), "nothing to compare with yet");
    assert!(!pass(&mut pace, 200, 100));
    assert!(!pass(&mut pace, 100, 90), "too soon to say");
    assert!(pass(&mut pace, 100, 90));
    assert!(!pass(&mut pace, 1000, 100));

    pace.others = Some(Instant::now());
    assert_eq!(pace.readers(quiet, None), 0);
    pace.others = Instant::now().checked_sub(Duration::from_millis(400));
    assert_eq!(pace.readers(quiet, None), share());
    // Counted from another moment, or not known.
    pace.look(Instant::now() + quiet * 60, || Some(Work::default()));
    pace.look(Instant::now() + quiet * 120, || None);
    assert_eq!(pace.readers(quiet, None), share());
}

#[test]
fn nothing_is_read_while_the_user_works_and_waiting_can_be_ended() {
    let folder = Folder::new();
    folder.write("a.txt");
    for (message, step) in [
        (Message::Stop, Step::Stop),
        (Message::Pause(true), Step::Paused),
    ] {
        let mut worker = worker(folder.setup());
        worker.setup.quiet_for = Box::new(|| Duration::ZERO);
        worker.sender.send(Message::Pause(false)).unwrap();
        let (sender, began) = (worker.sender.clone(), Instant::now());
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(100));
            sender.send(message).unwrap();
        });
        assert_eq!(worker.read(), step);
        assert!(began.elapsed() < Duration::from_secs(1));
        assert_eq!(worker.store.read().unwrap().len(), 0);
    }
}

#[test]
fn what_is_known_can_be_searched_before_everything_is_read_again() {
    let folder = Folder::new();
    folder.write("a.txt");
    let location = Location::start(folder.setup()).unwrap();
    wait_for("reading", || is_current(&location, &folder));
    drop(location);
    let mut setup = folder.setup();
    setup.delay = Duration::from_millis(400);
    let began = Instant::now();
    let location = Location::start(setup).unwrap();
    wait_for("loading", || location.state().items == 1);
    assert!(location.state().updated_ms.is_none());
    wait_for("reading", || location.state().updated_ms.is_some());
    assert!(began.elapsed() >= Duration::from_millis(400));
}

#[test]
fn a_thread_that_nobody_waits_for_leaves_the_file_alone() {
    let folder = Folder::new();
    folder.write("a.txt");
    let mut worker = worker(folder.setup());
    worker.abandoned.store(true, Ordering::Relaxed);
    assert_eq!(worker.read(), Step::Follow);
    worker.save();
    assert!(!folder.0.join("index").exists());
}

/// Programs use folders such as `~nsu.tmp` all the time.
#[test]
fn a_name_that_looks_short_does_not_lead_to_reading_everything() {
    let folder = Folder::new();
    folder.write("long name/a.txt");
    folder.write("cache~1/a.txt");
    let mut worker = worker(folder.setup());
    worker.setup.excluded = Excluded(vec![join(&worker.setup.path, "cache~1")]);
    // Changes are reported, so nothing else asks for another reading.
    assert_eq!(worker.read(), Step::Follow);
    worker.check_at = None;
    for path in ["cache~1", "~nsu.tmp"] {
        let path = join(path, "b.txt");
        assert_eq!(worker.apply(vec![Change::Touched(path)]), None);
        assert_eq!(worker.check_at, None);
    }
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink("long name", folder.files().join("long~1")).unwrap();
        folder.write("long name/b.txt");
        let path = join("long~1", "b.txt");
        assert_eq!(worker.apply(vec![Change::Touched(path)]), None);
        assert_eq!(worker.check_at, None);
        assert!(worker.find(&join("long name", "b.txt")).is_some());
    }
}

/// Changes files at random and reports it as Windows does, but late and in groups, so that much
/// of what is reported is out of date when it is looked at.
#[test]
fn whatever_happens_the_names_are_those_on_the_disk() {
    for seed in 1..=60 {
        let folder = Folder::new();
        let mut random = Random(seed * 0x9E37_79B9);
        let mut worker = worker(folder.setup());
        let store = worker.store.clone();
        assert_eq!(worker.read(), Step::Follow);
        let mut changes = vec![];
        for step in 0..150 {
            let name = |random: &mut Random| {
                let depth = 1 + random.below(3);
                let names = (0..depth).map(|_| ["a", "b", "文件", "d"][random.below(4)]);
                names
                    .collect::<Vec<_>>()
                    .join(std::path::MAIN_SEPARATOR_STR)
            };
            let path = name(&mut random);
            let full = folder.files().join(&path);
            match random.below(6) {
                0 | 1 if fs::create_dir(&full).is_ok() => changes.push(Change::Touched(path)),
                2 if !full.is_dir() && fs::write(&full, "x".repeat(step)).is_ok() => {
                    changes.push(Change::Touched(path));
                }
                3 if fs::remove_file(&full).is_ok() || fs::remove_dir_all(&full).is_ok() => {
                    changes.push(Change::Gone(path));
                }
                4 | 5 => {
                    let to = name(&mut random);
                    let target = folder.files().join(&to);
                    if !target.exists() && fs::rename(&full, &target).is_ok() {
                        if random.below(2) == 0 {
                            changes.push(Change::Renamed { from: path, to });
                        } else {
                            changes.push(Change::Gone(path));
                            changes.push(Change::Touched(to));
                        }
                    }
                }
                _ => {}
            }
            match random.below(12) {
                // Everything is read while there are changes.
                0 => {
                    for change in changes.drain(..) {
                        worker.sender.send(Message::Change(change)).unwrap();
                    }
                    assert_eq!(worker.read(), Step::Follow);
                    assert_eq!(known(&store), on_disk(&folder.files()), "{seed} {step}");
                }
                1 | 2 => {
                    assert_eq!(worker.apply(std::mem::take(&mut changes)), None);
                    assert_eq!(known(&store), on_disk(&folder.files()), "{seed} {step}");
                }
                3 => store.write().unwrap().compact(),
                _ => {}
            }
        }
    }
}
