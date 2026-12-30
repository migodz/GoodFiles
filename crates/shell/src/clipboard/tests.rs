use super::*;
use crate::data::Medium;
use crate::data::tests::{Offer, file_list};
use crate::testing::Events;
use gf_contracts::shell::{ClipboardContent, Receive, ReceiveFiles, ReceiveFrom, Received};
use std::time::Instant;
use windows::Win32::System::Com::TYMED_HGLOBAL;

fn clear() {
    put(Vec::new());
}

fn on_clipboard<T: Send + 'static>(look: impl Fn(&IDataObject) -> T + Send + 'static) -> T {
    crate::sta::run(move || {
        let _turn = Turn::take();
        Ok(look(&contents().unwrap()))
    })
    .unwrap()
}

/// Fills the clipboard like another application that has no OLE.
fn put(formats: Vec<(u16, Vec<u8>)>) -> u32 {
    crate::sta::run(move || {
        let _turn = Turn::take();
        let _open = Open::try_now(HWND::default())?;
        // SAFETY: the clipboard is open and takes the memory.
        unsafe {
            EmptyClipboard().unwrap();
            for (format, bytes) in formats {
                let memory = data::global(&bytes).unwrap();
                SetClipboardData(format.into(), Some(HANDLE(memory.0))).unwrap();
            }
        }
        Ok(())
    })
    .unwrap();
    version()
}

fn files(effect: u32) -> Vec<(u16, Vec<u8>)> {
    let preferred = data::format(CFSTR_PREFERREDDROPEFFECT);
    vec![
        (CF_HDROP.0, file_list(&["C:\\说明 1.txt"])),
        (preferred, effect.to_le_bytes().to_vec()),
    ]
}

fn put_files(effect: u32) -> u32 {
    put(files(effect))
}

/// The same, and then keeps the clipboard open for a while. Nothing here can read it before.
/// Returns while it is open.
fn put_and_hold(formats: Vec<(u16, Vec<u8>)>, time: Duration) -> std::thread::JoinHandle<()> {
    let (send, held) = mpsc::channel();
    let thread = std::thread::spawn(move || {
        let turn = Turn::take();
        // SAFETY: a plain call. Threads of one process only exclude each other with a window.
        let window = unsafe {
            CreateWindowExW(
                WINDOW_EX_STYLE(0),
                w!("STATIC"),
                None,
                WINDOW_STYLE(0),
                0,
                0,
                0,
                0,
                Some(HWND_MESSAGE),
                None,
                None,
                None,
            )
        }
        .unwrap();
        fill(window, &formats).unwrap();
        let open = Open::try_now(window).unwrap();
        drop(turn);
        send.send(()).unwrap();
        std::thread::sleep(time);
        drop(open);
        // SAFETY: as above.
        unsafe { DestroyWindow(window) }.unwrap();
    });
    held.recv().unwrap();
    thread
}

#[test]
fn a_clipboard_that_was_held_is_read_when_it_is_free() {
    let _one = exclusive();
    let events = Events::default();
    let runtime = events.runtime(|_| ());
    let context = runtime.context();
    let holder = put_and_hold(files(2), Duration::from_millis(1500));
    let version = version();
    let answer = context.call::<GetClipboardFiles>(Empty {});
    assert_eq!(answer.unwrap_err().code, ErrorCode::Unavailable);
    // Not what was there before.
    let nothing = events.next::<ClipboardFiles>(|files| files.version == version);
    assert!(nothing.paths.is_empty());
    // Nobody copies or asks again.
    let files =
        events.next::<ClipboardFiles>(|files| files.version == version && !files.paths.is_empty());
    assert_eq!(files.paths, ["C:\\说明 1.txt"]);
    assert_eq!(files.effect, TransferEffect::Move);
    let files = context.call::<GetClipboardFiles>(Empty {}).unwrap();
    assert_eq!(files.paths.len(), 1);
    holder.join().unwrap();
    runtime.stop();
    clear();
}

/// The thread of an application that offers data objects. It stays, because Wine has a single
/// thread for this in a process and never takes another one.
fn application() -> &'static Owner {
    static ONE: OnceLock<Owner> = OnceLock::new();
    ONE.get_or_init(|| Owner::start(|| ()))
}

#[test]
fn the_answer_of_a_slow_application_still_counts() {
    let _one = exclusive();
    let events = Events::default();
    let runtime = events.runtime(|_| ());
    let context = runtime.context();
    let offer = |_| {
        offer(Offered {
            data: Offer {
                wait: PATIENCE + Duration::from_millis(600),
                ..Offer::with(&[(CF_HDROP.0, -1, &file_list(&["D:\\a"]))])
            }
            .into(),
            paths: Vec::new(),
            preferred: DROPEFFECT_COPY,
        })
    };
    application().run(offer).unwrap();
    let answer = context.call::<GetClipboardFiles>(Empty {});
    assert_eq!(answer.unwrap_err().code, ErrorCode::Unavailable);
    let files = events.next::<ClipboardFiles>(|files| !files.paths.is_empty());
    assert_eq!(files.paths, ["D:\\a"]);
    runtime.stop();
    clear();
}

#[test]
fn what_is_copied_after_a_paste_stays() {
    let _one = exclusive();
    let pasted = put_files(2);
    let newer = put_files(5);
    // As if it came between the check of the version and the moment when the clipboard opens.
    let after = |version| {
        crate::sta::run(move || empty(HWND::default(), version)).unwrap();
        on_clipboard(|data| data::paths(data).unwrap().len())
    };
    assert_eq!(after(pasted), 1);
    assert_eq!(version(), newer);
    assert_eq!(after(newer), 0);
    clear();
}

#[test]
fn many_files_stay_on_the_clipboard_after_the_end_unless_it_has_changed() {
    let _one = exclusive();
    let end = |changed: bool| {
        let offer = |_| {
            let paths = (0..20_000).map(|number| format!("D:\\资料\\一个较长的名称 {number}.txt"));
            offer(Offered {
                data: Offer::with(&[(CF_UNICODETEXT.0, -1, b"a\0\0\0")]).into(),
                paths: paths.map(PathBuf::from).collect(),
                preferred: DROPEFFECT_MOVE,
            })
        };
        application().run(offer).unwrap();
        if changed {
            put_files(5);
        }
        let keep = |window| {
            let start = Instant::now();
            keep_after_end(window);
            Ok(start.elapsed())
        };
        let time = application().run(keep).unwrap();
        println!("keeping 20,000 paths: {time:?}");
        assert!(time < TO_KEEP, "{time:?}");
        on_clipboard(|data| (data::paths(data).unwrap(), data::preferred(data).unwrap()))
    };
    let (paths, effect) = end(false);
    assert_eq!((paths.len(), effect), (20_000, TransferEffect::Move));
    assert_eq!(paths[19_999], "D:\\资料\\一个较长的名称 19999.txt");
    assert_eq!(
        end(true),
        (vec!["C:\\说明 1.txt".into()], TransferEffect::Copy)
    );
    clear();
}

#[test]
fn starting_waits_for_nobody_and_misses_nothing() {
    let _one = exclusive();
    let (release, blocked) = mpsc::channel::<()>();
    let (send, changes) = mpsc::channel();
    let owner = Owner::start(move || {
        let _ = send.send(());
        let _ = blocked.recv();
    });
    // The thread may be ready already or not; a task never gets lost.
    put_files(5);
    changes.recv_timeout(Duration::from_secs(5)).unwrap();
    drop(release);
    assert_eq!(owner.run(|window| Ok(window.is_invalid())), Ok(false));
    owner.end();
    while owner.tasks.list().is_some() {
        std::thread::sleep(Duration::from_millis(5));
    }
    let start = Instant::now();
    assert!(owner.run(|_| Ok(())).is_err());
    assert!(start.elapsed() < Duration::from_secs(1));
    clear();
}

#[test]
fn files_are_announced_and_leave_after_a_move() {
    let _one = exclusive();
    let events = Events::default();
    let runtime = events.runtime(|_| ());
    let context = runtime.context();

    let copied = put_files(5);
    let files = context.call::<GetClipboardFiles>(Empty {}).unwrap();
    assert_eq!(files.paths, ["C:\\说明 1.txt"]);
    assert_eq!(files.effect, TransferEffect::Copy);
    assert_eq!((files.version, files.content), (copied, None));

    let cut = put_files(2);
    let changed = events.next::<ClipboardFiles>(|files| files.version == cut);
    assert_eq!(changed.effect, TransferEffect::Move);
    assert_eq!(changed.paths, files.paths);

    let finish = |version, effect| {
        let paste = PasteFinished { version, effect };
        context.call::<FinishPaste>(paste).unwrap();
        context.call::<GetClipboardFiles>(Empty {}).unwrap().paths
    };
    // Something that was pasted before the clipboard changed.
    assert_eq!(finish(copied, TransferEffect::Move).len(), 1);
    // A copy can be pasted again.
    assert_eq!(finish(cut, TransferEffect::Copy).len(), 1);
    assert!(finish(cut, TransferEffect::Move).is_empty());
    events.next::<ClipboardFiles>(|files| files.version > cut && files.paths.is_empty());
    runtime.stop();
    clear();
}

#[test]
fn a_picture_is_fetched_from_the_clipboard_unless_it_has_changed() {
    let _one = exclusive();
    let events = Events::default();
    let runtime = events.runtime(|_| ());
    let context = runtime.context();
    let version = put(vec![(data::format(data::PNG), b"\x89PNG".to_vec())]);
    let ask = |receive, version| {
        let from = ReceiveFrom::Clipboard { version };
        context.call::<Receive>(ReceiveFiles { receive, from })
    };
    let files = context.call::<GetClipboardFiles>(Empty {}).unwrap();
    assert_eq!(files.content, Some(ClipboardContent::Image));
    assert_eq!(ask(1, version - 1).unwrap_err().code, ErrorCode::NotFound);
    ask(2, version).unwrap();
    let received = events.next::<Received>(|received| received.finished);
    assert_eq!((received.receive, received.error), (2, None));
    assert_eq!(std::fs::read(&received.paths[0]).unwrap(), b"\x89PNG");
    runtime.stop();
    clear();
}

#[test]
fn text_arrives_complete_and_is_offered_as_text() {
    let _one = exclusive();
    let runtime = Events::default().runtime(|_| ());
    let context = runtime.context();
    let text = "D:\\资料\\😀.txt\r\nline";
    context
        .call::<SetClipboardText>(ClipboardText { text: text.into() })
        .unwrap();
    let files = context.call::<GetClipboardFiles>(Empty {}).unwrap();
    assert_eq!(files.content, Some(ClipboardContent::Text));
    assert!(files.paths.is_empty());
    let units: Vec<u16> = on_clipboard(|data| {
        let request = data::request(CF_UNICODETEXT.0, -1, TYMED_HGLOBAL.0);
        let medium = Medium::get(data, &request).unwrap();
        let memory = medium.memory().unwrap();
        memory
            .as_chunks()
            .0
            .iter()
            .map(|unit| u16::from_le_bytes(*unit))
            .collect()
    });
    let units: Vec<u16> = units.into_iter().take_while(|&unit| unit != 0).collect();
    assert_eq!(String::from_utf16(&units).unwrap(), text);
    runtime.stop();
    clear();
}

#[test]
fn the_source_of_a_move_hears_that_it_has_nothing_to_delete() {
    let offer: IDataObject = Offer::default().into();
    tell_moved(&offer);
    let number = |name| data::number(&offer, data::format(name));
    assert_eq!(number(CFSTR_PERFORMEDDROPEFFECT), Some(0));
    assert_eq!(number(CFSTR_PASTESUCCEEDED), Some(2));
}

#[test]
fn applications_that_do_not_answer_hold_up_nobody() {
    let clipboard = Clipboard::default();
    let limit = Duration::from_millis(30);
    let (release, blocked) = mpsc::channel::<()>();
    let blocked = Arc::new(Mutex::new(blocked));
    let start = Instant::now();
    for _ in 0..MAX_READERS + 5 {
        let blocked = blocked.clone();
        let answer = clipboard.aside(limit, move || {
            let _ = blocked.lock().unwrap().recv();
            Ok(())
        });
        assert_eq!(answer.unwrap_err().code, ErrorCode::Unavailable);
    }
    assert!(start.elapsed() < Duration::from_secs(2));
    assert_eq!(clipboard.readers.load(Ordering::Acquire), MAX_READERS);
    drop(release);
    while clipboard.readers.load(Ordering::Acquire) > 0 {
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(clipboard.aside(PATIENCE, || Ok(1)), Ok(1));
}

#[test]
fn too_many_files_for_one_message_are_not_offered() {
    let paths = vec!["C:\\a".to_owned(); MOST + 1];
    assert!(few_enough(&paths[1..]));
    assert!(!few_enough(&paths));
}
