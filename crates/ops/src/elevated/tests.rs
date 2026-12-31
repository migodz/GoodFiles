use super::protocol::{PART, VERSION, read_answer};
use super::serve::{Busy, Serve};
use super::*;
use crate::disk::{FileId, ItemKind};
use gf_contracts::ops::ProtectedEntry;
use std::collections::BTreeMap;
use std::fs;
use std::net::{TcpListener, TcpStream};
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, AtomicUsize, Ordering};

#[cfg(not(windows))]
fn local() -> crate::disk::portable::Portable {
    crate::disk::portable::Portable::new(None)
}

#[cfg(windows)]
fn local() -> crate::disk::windows::WindowsDisk {
    crate::disk::windows::WindowsDisk
}

/// The real helper in a process of its own, only without administrator rights.
#[cfg(windows)]
mod real;

#[cfg(windows)]
use real::connected;

#[cfg(not(windows))]
fn connected() -> Elevated {
    let server = Server::default();
    server.connect("me", usize::MAX).unwrap()
}

/// The part of the helper that answers, on threads of this process.
struct Server {
    disk: Arc<dyn Disk>,
    busy: Arc<Busy>,
    sign_of_life: Duration,
}

impl Default for Server {
    fn default() -> Self {
        Self::of(Arc::new(local()))
    }
}

impl Server {
    fn of(disk: Arc<dyn Disk>) -> Self {
        Self {
            disk,
            busy: Arc::new(Busy::new()),
            sign_of_life: SIGN_OF_LIFE,
        }
    }

    /// The connections break when the answer number `limit` would be sent: its step happened.
    fn connect(&self, user: &str, limit: usize) -> io::Result<Elevated> {
        let left = Arc::new(AtomicUsize::new(limit));
        let threads = Arc::new(Mutex::new(vec![]));
        let links = (0..CONNECTIONS)
            .map(|_| {
                let (link, stream) = pair();
                let (disk, left) = (self.disk.clone(), left.clone());
                let busy = self.busy.clone();
                let thread = std::thread::spawn(move || {
                    let serve = Serve {
                        disk: &*disk,
                        read: portable_read,
                        user: "me",
                        busy: &busy,
                    };
                    let _ = serve.serve(Cut { stream, left });
                });
                threads.lock().unwrap().push(thread);
                Box::new(link) as Box<dyn Link>
            })
            .collect();
        Elevated::new(links, user, self.sign_of_life, move |_| {
            for thread in threads.lock().unwrap().drain(..) {
                thread.join().unwrap();
            }
            true
        })
    }
}

fn portable_read(folder: &Path) -> io::Result<Vec<ProtectedEntry>> {
    let describe = |(name, facts): (OsString, Facts)| ProtectedEntry {
        name: crate::names::wide(&name),
        size: (!facts.is_folder()).then_some(facts.size as f64),
        modified_ms: facts.modified_ms(),
        created_ms: facts.created_ms(),
        attributes: facts.attributes,
        reparse_tag: 0,
    };
    Ok(local().list(folder)?.into_iter().map(describe).collect())
}

struct Cut {
    stream: TcpStream,
    left: Arc<AtomicUsize>,
}

impl Read for Cut {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        self.stream.read(buffer)
    }
}

impl Write for Cut {
    fn write(&mut self, buffer: &[u8]) -> io::Result<usize> {
        // Whole messages arrive here, and all connections break together.
        let less = |left: usize| left.checked_sub(1);
        let order = (Ordering::SeqCst, Ordering::SeqCst);
        if self.left.try_update(order.0, order.1, less).is_err() {
            return Err(ErrorKind::BrokenPipe.into());
        }
        self.stream.write_all(buffer)?;
        Ok(buffer.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

fn pair() -> (TcpStream, TcpStream) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let there = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
    let here = listener.accept().unwrap().0;
    for end in [&here, &there] {
        end.set_nodelay(true).unwrap();
    }
    (here, there)
}

/// A folder of its own for each test.
struct Place(PathBuf);

impl Place {
    fn new() -> Self {
        static LAST: AtomicU32 = AtomicU32::new(0);
        let number = LAST.fetch_add(1, Ordering::Relaxed);
        let name = format!("gf-elevated-{}-{number}", std::process::id());
        let folder = crate::paths::exact(&std::env::temp_dir().join(name)).unwrap();
        let _ = fs::remove_dir_all(&folder);
        fs::create_dir_all(&folder).unwrap();
        Self(folder)
    }

    fn file(&self, name: &str, contents: impl AsRef<[u8]>) -> PathBuf {
        let path = self.0.join(name);
        fs::write(&path, contents).unwrap();
        path
    }
}

impl Drop for Place {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn facts() -> Facts {
    Facts {
        kind: ItemKind::Link { folder: true },
        size: u64::MAX,
        modified: i64::MIN,
        created: 7,
        attributes: 0x8000_0000,
        id: Some(FileId {
            volume: 1 << 63,
            file: u128::MAX - 1,
        }),
    }
}

#[test]
fn requests_arrive_as_they_were_sent() {
    let path = |name: &str| PathBuf::from(name);
    let other = Facts {
        kind: ItemKind::File,
        id: None,
        ..facts()
    };
    let requests = [
        Request::Hello {
            version: VERSION.into(),
            user: "S-1-5-21".into(),
        },
        Request::Facts(path("/资料 😀/a. ")),
        Request::List(path("/")),
        Request::ListFollowed(path("/a")),
        Request::ListJudged(path("/a"), facts()),
        Request::SetAttributesJudged(path("/a"), facts(), 0x21),
        Request::RemoveFolderJudged(path("/a"), facts()),
        Request::CreateFolder(path("/a"), None),
        Request::CreateFolder(path("/a"), Some(path("/b"))),
        Request::Copy(path("/a"), path("/b")),
        Request::Flush(vec![]),
        Request::Flush(vec![path("/a"), path("/b"), path("/c")]),
        Request::KeepsAll(path("/a"), path("/b")),
        Request::SameContents(path("/a"), path("/b")),
        Request::Rename(path("/a"), path("/b")),
        Request::Replace(path("/a"), path("/b")),
        Request::FinishFolder(path("/a"), facts()),
        Request::SetAttributes(path("/a"), 0x8000_0001),
        Request::RemoveFile(path("/a"), other),
        Request::RemoveFolder(path("/a")),
        Request::Recycle(path("/a")),
        Request::Unrecycle(path("/a"), path("/b")),
        Request::Read(path("/a")),
        Request::Wait,
    ];
    let mut stream = vec![];
    for request in &requests {
        request.write(&mut stream).unwrap();
    }
    let mut left = &*stream;
    for request in &requests {
        assert_eq!(Request::read(&mut left).unwrap(), *request);
    }
    assert!(left.is_empty());
    assert!(Request::read(&mut left).is_err());
}

#[cfg(windows)]
#[test]
fn names_that_are_not_valid_unicode_arrive_unchanged() {
    use std::os::windows::ffi::OsStringExt;
    let name = OsString::from_wide(&[0x5C, 0xD800, 0x41, 0xDFFF]);
    let mut stream = vec![];
    let request = Request::Facts(name.into());
    request.write(&mut stream).unwrap();
    assert_eq!(Request::read(&mut &*stream).unwrap(), request);
}

#[test]
fn errors_keep_their_meaning() {
    let sent = |reply: Reply| {
        let mut stream = vec![];
        reply.write(&mut stream).unwrap();
        Reply::read(&mut &*stream).unwrap()
    };
    for error in [
        io::Error::from_raw_os_error(5),
        io::Error::from_raw_os_error(0x8007_0005_u32.cast_signed()),
        ErrorKind::CrossesDevices.into(),
        ErrorKind::DirectoryNotEmpty.into(),
        ErrorKind::Other.into(),
    ] {
        let expected = (error.kind(), error.raw_os_error());
        let Reply::Io(found) = sent(Reply::Io(error)) else {
            panic!("another reply");
        };
        assert_eq!((found.kind(), found.raw_os_error()), expected);
    }
    let error = ErrorInfo {
        os_code: Some(0x8007_0020),
        ..ErrorInfo::new(ErrorCode::InUse).at(r"C:\资料")
    };
    let Reply::Failed(found) = sent(Reply::Failed(error.clone())) else {
        panic!("another reply");
    };
    assert_eq!(found, error);
}

#[test]
fn damaged_messages_are_refused() {
    let mut whole = vec![];
    Request::RemoveFile("/a".into(), facts())
        .write(&mut whole)
        .unwrap();
    for length in 0..whole.len() {
        assert!(Request::read(&mut &whole[..length]).is_err());
        // Shorter than its contents need, but complete by its own account.
        if length >= 4 {
            let mut short = whole[..length].to_vec();
            short[..4].copy_from_slice(&(length as u32 - 4).to_le_bytes());
            assert!(Request::read(&mut &*short).is_err());
        }
    }
    let mut longer = whole.clone();
    longer.push(0);
    longer[..4].copy_from_slice(&(whole.len() as u32 - 3).to_le_bytes());
    assert!(Request::read(&mut &*longer).is_err());
    // Numbers that ask for more memory than there is.
    assert!(Request::read(&mut &[0xFF; 64][..]).is_err());
    let mut many = vec![5, 0, 0, 0, 6];
    many.extend(u32::MAX.to_le_bytes());
    assert!(Request::read(&mut &*many).is_err());
    assert!(read_answer(&mut &[1, 0, 0, 0, 2][..]).is_err());
}

fn go(_: u64) -> Result<()> {
    Ok(())
}

#[test]
fn every_step_works_through_the_helper() {
    let place = Place::new();
    let elevated = connected();
    let disk = local();
    let a = place.file("a", vec![7; (3 << 20) + 5]);
    let kind = |result: io::Result<()>| result.unwrap_err().kind();

    assert_eq!(elevated.facts(&a).unwrap(), disk.facts(&a).unwrap());
    let missing = place.0.join("missing");
    assert_eq!(
        elevated.facts(&missing).unwrap_err().kind(),
        ErrorKind::NotFound
    );

    let folder = place.0.join("文件夹");
    elevated.create_folder(&folder, None).unwrap();
    let like = place.0.join("like");
    elevated.create_folder(&like, Some(&folder)).unwrap();
    assert_eq!(
        kind(elevated.create_folder(&folder, None)),
        ErrorKind::AlreadyExists
    );

    let mut bytes = 0;
    let b = folder.join("b");
    elevated
        .copy(&a, &b, &mut |more| {
            bytes += more;
            Ok(())
        })
        .unwrap();
    assert_eq!(bytes, (3 << 20) + 5);
    elevated.flush(&[&a, &b]).unwrap();
    assert!(elevated.same_contents(&a, &b, &mut go).unwrap());
    let c = place.file("c", vec![8; (3 << 20) + 5]);
    assert!(!elevated.same_contents(&a, &c, &mut go).unwrap());
    let error = elevated.copy(&missing, &like.join("x"), &mut go);
    assert_eq!(error.unwrap_err().code, ErrorCode::NotFound);

    assert_eq!(kind(elevated.rename(&a, &c)), ErrorKind::AlreadyExists);
    let d = place.0.join("d");
    elevated.rename(&a, &d).unwrap();
    elevated.replace(&d, &c).unwrap();
    assert_eq!(fs::read(&c).unwrap()[0], 7);

    let old = Facts {
        modified: 130_000_000_000_000_000,
        ..disk.facts(&like).unwrap()
    };
    elevated.finish_folder(&like, &old).unwrap();
    assert_eq!(disk.facts(&like).unwrap().modified, old.modified);
    let before = disk.facts(&c).unwrap();
    elevated.set_attributes(&c, before.attributes | 1).unwrap();
    assert_eq!(disk.facts(&c).unwrap().attributes & 1, 1);
    elevated.set_attributes(&c, before.attributes).unwrap();

    let expected = disk.facts(&c).unwrap();
    let other = Facts {
        size: 1,
        ..expected
    };
    let changed = elevated.remove_file(&c, &other).unwrap_err();
    assert_eq!(changed.code, ErrorCode::Changed);
    assert!(changed.path.is_some());
    elevated.remove_file(&c, &expected).unwrap();
    assert_eq!(
        kind(elevated.remove_folder(&folder)),
        ErrorKind::DirectoryNotEmpty
    );
    elevated.remove_folder(&like).unwrap();
    assert_eq!(fs::read_dir(&place.0).unwrap().count(), 1);
    assert!(!elevated.is_broken());
}

#[test]
fn a_large_folder_arrives_in_parts() {
    let place = Place::new();
    for number in 0..PART + 10 {
        fs::write(place.0.join(format!("{number}")), "").unwrap();
    }
    let elevated = connected();
    let sorted = |mut entries: Vec<(OsString, Facts)>| {
        entries.sort_by(|a, b| a.0.cmp(&b.0));
        entries
    };
    let found = sorted(elevated.list(&place.0).unwrap());
    assert_eq!(found, sorted(local().list(&place.0).unwrap()));
    let read = elevated.read(&place.0).unwrap();
    assert_eq!(read.entries.len(), PART + 10);
}

#[test]
fn many_files_with_long_paths_are_flushed() {
    let place = Place::new();
    let mut folder = place.0.clone();
    while folder.as_os_str().len() < 3500 {
        folder.push("a".repeat(200));
    }
    fs::create_dir_all(&folder).unwrap();
    let file = folder.join("file");
    fs::write(&file, "1").unwrap();
    // More than fits into one message.
    let files = vec![&*file; 3000];
    let elevated = connected();
    elevated.flush(&files).unwrap();
    elevated.flush(&[]).unwrap();
    assert!(elevated.flush(&[&file, &folder.join("missing")]).is_err());
    assert!(!elevated.is_broken());
}

#[test]
fn a_stopped_copy_leaves_nothing_and_keeps_its_reason() {
    let place = Place::new();
    let from = place.file("from", vec![1; 8 << 20]);
    let to = place.0.join("to");
    let elevated = connected();
    let mut seen = 0;
    let mut step = |more| {
        seen += more;
        if seen > 2 << 20 {
            return Err(ErrorCode::DiskFull.into());
        }
        Ok(())
    };
    let error = elevated.copy(&from, &to, &mut step).unwrap_err();
    assert_eq!(error.code, ErrorCode::DiskFull);
    assert!(!to.exists());
    // The helper goes on with the next step.
    elevated.copy(&from, &to, &mut go).unwrap();
}

#[test]
fn many_threads_share_the_connections() {
    let place = Place::new();
    let elevated = connected();
    std::thread::scope(|scope| {
        for number in 0..CONNECTIONS * 3 {
            let (elevated, place) = (&elevated, &place);
            scope.spawn(move || {
                for turn in 0..20 {
                    let from = place.file(&format!("{number}-{turn}"), "x");
                    let to = place.0.join(format!("to-{number}-{turn}"));
                    elevated.copy(&from, &to, &mut go).unwrap();
                    assert_eq!(elevated.facts(&to).unwrap().size, 1);
                }
            });
        }
    });
}

#[test]
fn nothing_goes_to_the_recycle_bin_of_someone_else() {
    let place = Place::new();
    let file = place.file("a", "a");
    let elevated = Server::default().connect("other", usize::MAX).unwrap();
    let error = elevated.recycle(&file).unwrap_err();
    assert_eq!(error.code, ErrorCode::NoRecycleBin);
    let error = elevated.unrecycle(&file, &place.0.join("b")).unwrap_err();
    assert_eq!(error.kind(), ErrorKind::PermissionDenied);
    assert!(file.exists());
}

#[test]
fn an_operation_that_waits_for_the_user_keeps_its_helper() {
    let server = Server {
        sign_of_life: Duration::from_millis(5),
        ..Server::default()
    };
    let elevated = server.connect("me", usize::MAX).unwrap();
    let begun = std::time::Instant::now();
    while server.busy.idle_since().is_none_or(|since| since <= begun) {
        assert!(begun.elapsed() < Duration::from_secs(20));
        std::thread::sleep(Duration::from_millis(1));
    }
    assert!(!elevated.is_broken());
}

#[test]
fn a_helper_that_does_not_end_is_told() {
    let (_other, link) = pair();
    let tries = Arc::new(AtomicUsize::new(0));
    let asked = tries.clone();
    let elevated = Elevated {
        links: Arc::new(Links {
            state: Mutex::new(State {
                idle: vec![Box::new(link)],
                broken: true,
            }),
            changed: Condvar::new(),
        }),
        ended: Box::new(move |_| asked.fetch_add(1, Ordering::SeqCst) >= 3),
    };
    assert!(!elevated.end());
    elevated.wait();
    assert_eq!(tries.load(Ordering::SeqCst), 4);
    assert!(elevated.end());
}

#[test]
fn errors_name_items_as_the_user_knows_them() {
    let sep = std::path::MAIN_SEPARATOR;
    let names = || {
        [
            (format!("{sep}server{sep}share"), "Z:".to_owned()),
            (format!("{sep}server{sep}share 2"), "Y:".to_owned()),
        ]
    };
    let name = |path: String| named(path, names());
    assert_eq!(name(format!("{sep}server{sep}share")), "Z:");
    assert_eq!(
        name(format!("{sep}server{sep}share{sep}a")),
        format!("Z:{sep}a")
    );
    assert_eq!(name(format!("{sep}server{sep}share 2")), "Y:");
    let other = format!("{sep}server{sep}share 3");
    assert_eq!(name(other.clone()), other);
}

#[test]
fn paths_that_are_not_exact_break_the_connection() {
    for path in ["a", "/a/../b"] {
        let elevated = connected();
        assert!(elevated.remove_folder(Path::new(path)).is_err());
        assert!(elevated.is_broken());
    }
}

/// Moves a folder, takes that back into a folder of the same name that appeared meanwhile, and
/// does it again, all with the helper.
#[test]
fn undoing_and_redoing_work_through_the_helper() {
    use crate::control::Control;
    use crate::journal::{End, Journal, Step};
    use crate::testing::{self, Notes, Transferring, reversal};
    use crate::transfer::{Conflicts, Entry, Mode};
    use crate::work::{Tools, Work};

    let place = testing::Place::new();
    place.put(&["src/folder/one", "src/folder/two", "dst/"]);
    let elevated = Server::of(place.disk()).connect("me", usize::MAX).unwrap();
    let journal: Journal = place.journal(place.disk());
    let run = |work: &mut dyn Work, step: Step| {
        let running = journal.begin(&summary(), step).unwrap();
        let result = work.run(&Tools {
            disk: &elevated,
            control: &Control::new(Arc::default()),
            recorder: &Records {
                recorder: &running,
                elevated: &elevated,
            },
            watch: &Notes::default(),
            conflicts: &Conflicts::new(None),
        });
        assert_eq!(result, Ok(vec![]));
        running.finish(End::Done, 1).unwrap();
    };
    let entries = vec![Entry {
        source: place.at("src/folder"),
        target: place.at("dst/folder"),
        decision: None,
    }];
    let mode = Mode::Move;
    run(&mut Transferring { mode, entries }, Step::Do);
    let moved = place.tree();
    assert!(moved.contains_key("dst/folder/two"));

    place.put(&["src/folder/new"]);
    let (step, mut work) = reversal(journal.undoable().unwrap().unwrap(), false);
    run(&mut work, step);
    let files = |tree: BTreeMap<String, String>| {
        let files = tree.into_keys().filter(|name| !name.ends_with('/'));
        files.collect::<Vec<_>>()
    };
    let merged = ["src/folder/new", "src/folder/one", "src/folder/two"];
    assert_eq!(files(place.tree()), merged);
    // Nothing is left to undo: the journal knows that all of it was taken back.
    assert!(journal.undoable().unwrap().is_none());

    let (step, mut work) = reversal(journal.redoable().unwrap().unwrap(), true);
    run(&mut work, step);
    let again = ["dst/folder/one", "dst/folder/two", "src/folder/new"];
    assert_eq!(files(place.tree()), again);
    assert!(!elevated.is_broken());
}

fn summary() -> gf_contracts::ops::OperationSummary {
    gf_contracts::ops::OperationSummary {
        kind: gf_contracts::ops::OperationKind::Move,
        origin: gf_contracts::ops::Origin::User,
        source: None,
        target: None,
        chosen_items: 0,
        sample: None,
        sample_kind: None,
    }
}

struct Notes(Mutex<usize>);

impl Recorder for Notes {
    fn prefix(&self) -> &str {
        "~gf-"
    }
    fn staging(&self, _: &Path) -> Result<()> {
        Ok(())
    }
    fn announce(&self, _: &[(Effect, Option<PathBuf>)]) -> Result<Vec<u64>> {
        *self.0.lock().unwrap() += 1;
        Ok(vec![1])
    }
    fn settle(&self, _: &[(u64, Option<Effect>)]) -> Result<()> {
        *self.0.lock().unwrap() += 1;
        Ok(())
    }
    fn reversed(&self, _: &[u64]) -> Result<()> {
        *self.0.lock().unwrap() += 1;
        Ok(())
    }
    fn kept(&self, _: u64, _: Stamp) -> Result<()> {
        *self.0.lock().unwrap() += 1;
        Ok(())
    }
    fn refine(&self, _: u64, _: &[Effect]) -> Result<Vec<u64>> {
        *self.0.lock().unwrap() += 1;
        Ok(vec![2])
    }
}

#[test]
fn after_a_lost_answer_nothing_is_tried_or_recorded() {
    let place = Place::new();
    let from = place.file("from", "a");
    let to = place.0.join("to");
    // The greetings and one answer.
    let elevated = Server::default().connect("me", CONNECTIONS + 1).unwrap();
    let notes = Notes(Mutex::new(0));
    let records = Records {
        recorder: &notes,
        elevated: &elevated,
    };
    elevated.facts(&from).unwrap();
    assert!(records.settle(&[(1, None)]).is_ok());
    let stamp = Stamp::of(Path::new(""), &facts());
    records.reversed(&[1]).unwrap();
    records.kept(1, stamp).unwrap();
    assert_eq!(records.refine(1, &[]).unwrap(), [2]);
    let error = elevated.rename(&from, &to).unwrap_err();
    assert_eq!(error.kind(), ErrorKind::BrokenPipe);
    // It happened all the same, which only the disk can tell.
    assert!(to.exists() && !from.exists());
    assert!(elevated.is_broken());
    assert!(elevated.facts(&to).is_err());
    assert!(elevated.copy(&to, &from, &mut go).is_err());
    assert!(records.settle(&[(1, None)]).is_err());
    assert!(records.announce(&[]).is_err());
    assert!(records.staging(&place.0).is_err());
    assert!(records.reversed(&[1]).is_err());
    assert!(records.kept(1, stamp).is_err());
    assert!(records.refine(1, &[]).is_err());
    assert_eq!(*notes.0.lock().unwrap(), 4);
}

/// Moves files while the helper disappears after every possible answer, then recovers without
/// administrator rights. Every file must be there once, complete, and the journal must know
/// where, so that undoing is possible.
#[cfg(not(windows))]
#[test]
fn a_move_survives_the_end_of_the_helper_at_every_step() {
    use crate::control::Control;
    use crate::disk::faulty::{Fault, Faulty};
    use crate::journal::{End, Journal, Step};
    use crate::transfer::{Conflicts, Entry, Mode, Phase, Transfer, Watch};
    use crate::work::Tools;

    struct Silent;
    impl Watch for Silent {
        fn total(&self, _: i64, _: i64) {}
        fn current(&self, _: &Path) {}
        fn phase(&self, _: Phase) {}
        fn conflicts(&self) {}
        fn created(&self, _: &Path) {}
        fn moved(&self, _: &Path, _: &Path) {}
        fn removed(&self, _: &Path) {}
    }

    for drives in [false, true] {
        for limit in CONNECTIONS.. {
            let place = Place::new();
            fs::create_dir_all(place.0.join("a/folder")).unwrap();
            fs::create_dir(place.0.join("b")).unwrap();
            for file in ["a/one", "a/two", "a/folder/three"] {
                place.file(file, file);
            }
            let disk = |drives: bool| {
                let disk = Faulty::new(local(), 0, Fault::Crash).quick();
                if drives {
                    disk.with_drives(&place.0)
                } else {
                    disk
                }
            };
            let server = Server::of(Arc::new(disk(drives)));
            let elevated = server.connect("me", limit).unwrap();
            let journal =
                Journal::open_quick(&place.0.join("journal"), Arc::new(disk(drives))).unwrap();
            let running = journal.begin(&summary(), Step::Do).unwrap();
            let tools = Tools {
                disk: &elevated,
                control: &Control::new(Arc::default()),
                recorder: &Records {
                    recorder: &running,
                    elevated: &elevated,
                },
                watch: &Silent,
                conflicts: &Conflicts::new(None),
            };
            let entries = ["one", "two", "folder"].map(|name| Entry {
                source: place.0.join("a").join(name),
                target: place.0.join("b").join(name),
                decision: None,
            });
            Transfer::new(&tools, Mode::Move).run(entries.into(), vec![]);
            let broken = elevated.is_broken();
            drop(elevated);
            if broken {
                drop(running);
                let recovered = journal.recover().unwrap();
                assert_eq!(recovered.waiting, 0, "{limit} {drives}");
            } else {
                running.finish(End::Done, 3).unwrap();
            }

            let at = |file: &str| {
                let read = |folder: &str| fs::read_to_string(place.0.join(folder).join(file)).ok();
                (read("a"), read("b"))
            };
            let undo = journal.undoable().unwrap();
            let effects = undo.map_or(vec![], |undo| undo.effects);
            for file in ["one", "two", "folder/three"] {
                let text = format!("a/{file}");
                let (old, new) = at(file);
                assert!(old.is_some() || new.is_some(), "{limit}: {file} is lost");
                for found in [&old, &new].into_iter().flatten() {
                    assert_eq!(*found, text, "{limit}: {file} is incomplete");
                }
                let top = place.0.join("b").join(file.split('/').next().unwrap());
                let known = effects.iter().any(|(_, effect)| {
                    matches!(effect, Effect::Moved { to: path, .. }
                        | Effect::Created { path, .. } if *path == top)
                });
                assert!(
                    new.is_none() || known,
                    "{limit} {drives}: {file} {effects:?}"
                );
            }
            for folder in ["a", "b"] {
                for item in fs::read_dir(place.0.join(folder)).into_iter().flatten() {
                    let name = item.unwrap().file_name().into_string().unwrap();
                    assert!(!name.starts_with("~gf-"), "{limit}: {name} is left");
                }
            }
            if !broken {
                assert!(limit > CONNECTIONS + 5);
                break;
            }
        }
    }
}
