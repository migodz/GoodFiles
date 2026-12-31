use super::*;
use crate::data::tests::{Offer, file_list};
use crate::incoming::tests::{entry, group};
use crate::testing::{Events, Folder, on_wine, run};
use gf_contracts::shell::{Receive, ReceiveFiles, ReceiveFrom, Received};
use gf_runtime::Runtime;
use std::sync::atomic::{AtomicU32, Ordering};
use windows::Win32::Foundation::E_OUTOFMEMORY;
use windows::Win32::Graphics::Gdi::ClientToScreen;
use windows::Win32::System::Ole::{CF_HDROP, CF_UNICODETEXT};
use windows::Win32::UI::Shell::{CFSTR_FILECONTENTS, CFSTR_FILEDESCRIPTORW, DROPDESCRIPTION};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DestroyWindow, WINDOW_EX_STYLE, WS_CHILD, WS_OVERLAPPED,
};
use windows::core::{Interface, w};

const ANY: u32 = 7;

struct Scene {
    runtime: Runtime,
    context: Context,
    events: Events,
    drops: Drops,
    window: HWND,
    target: IDropTarget,
    /// Released after everything else.
    _apartment: Apartment,
}

fn window(parent: Option<HWND>) -> HWND {
    let style = if parent.is_some() {
        WS_CHILD
    } else {
        WS_OVERLAPPED
    };
    let none = WINDOW_EX_STYLE(0);
    // SAFETY: a plain call. The window is never shown.
    unsafe {
        CreateWindowExW(
            none,
            w!("STATIC"),
            None,
            style,
            40,
            30,
            400,
            300,
            parent,
            None,
            None,
            None,
        )
    }
    .unwrap()
}

impl Scene {
    fn new(folder: &Folder) -> Self {
        let apartment = Apartment::enter().unwrap();
        let (runtime, events, drops) = run(folder);
        let context = runtime.context().for_window(WindowId(1));
        let window = window(None);
        let target = Target::new(drops.0.clone(), &context, window).into();
        Self {
            runtime,
            context,
            events,
            drops,
            window,
            target,
            _apartment: apartment,
        }
    }

    /// A place inside the window, as Windows passes it.
    fn at(&self, x: i32, y: i32) -> POINTL {
        let mut point = POINT { x, y };
        // SAFETY: a plain call.
        unsafe { ClientToScreen(self.window, &mut point) }.unwrap();
        POINTL {
            x: point.x,
            y: point.y,
        }
    }

    fn answer(&self, effect: Option<TransferEffect>) {
        let name = Some("资料".to_owned());
        self.context
            .call::<SetDropTarget>(DropTarget { effect, name })
            .unwrap();
    }

    /// Answers with what the interface hears of it, and forgets what came before.
    fn enter(&self, data: &IDataObject, allowed: u32, keys: MODIFIERKEYS_FLAGS) -> Vec<DragOver> {
        self.events.forget();
        let mut effect = DROPEFFECT(allowed);
        // SAFETY: plain calls, here and below.
        unsafe {
            self.target
                .DragEnter(data, keys, self.at(30, 20), &mut effect)
        }
        .unwrap();
        assert_eq!(effect, DROPEFFECT_NONE);
        // What the data holds is asked on another thread, and this one gives it out.
        let start = Instant::now();
        while !self
            .told()
            .iter()
            .any(|over| over.phase == DragPhase::Enter)
        {
            assert!(start.elapsed() < Duration::from_secs(10));
            pump();
        }
        self.told()
    }

    /// Everything until something of this phase has come.
    fn until(&self, phase: DragPhase) -> Vec<DragOver> {
        self.events.next::<DragOver>(|over| over.phase == phase);
        self.told()
    }

    fn over(&self, x: i32) -> u32 {
        let mut effect = DROPEFFECT(ANY);
        // SAFETY: as above.
        unsafe {
            self.target
                .DragOver(MK_CONTROL, self.at(x, 20), &mut effect)
        }
        .unwrap();
        effect.0
    }

    fn drop(&self, data: &IDataObject) -> u32 {
        let mut effect = DROPEFFECT(ANY);
        let keys = MODIFIERKEYS_FLAGS(0);
        // SAFETY: as above.
        unsafe { self.target.Drop(data, keys, self.at(30, 20), &mut effect) }.unwrap();
        effect.0
    }

    /// What was fetched of the last drop.
    fn received(&self, receive: u32) -> String {
        let from = ReceiveFrom::Drop;
        let ask = ReceiveFiles { receive, from };
        self.context.call::<Receive>(ask).unwrap();
        let received = |received: &Received| received.finished && received.receive == receive;
        let received = self.events.next(received);
        assert_eq!((received.error, received.paths.len()), (None, 1));
        received.paths[0].clone()
    }

    fn told(&self) -> Vec<DragOver> {
        self.events.of()
    }
}

impl Drop for Scene {
    fn drop(&mut self) {
        self.runtime.stop();
        // SAFETY: a plain call.
        let _ = unsafe { DestroyWindow(self.window) };
    }
}

fn pump() {
    let mut message = MSG::default();
    // SAFETY: plain calls; `message` outlives them.
    unsafe {
        MsgWaitForMultipleObjectsEx(None, 5, QS_ALLINPUT, MWMO_INPUTAVAILABLE);
        while PeekMessageW(&mut message, None, 0, 0, PM_REMOVE).as_bool() {
            DispatchMessageW(&message);
        }
    }
}

fn files() -> IDataObject {
    let list = file_list(&["C:\\a.txt", "D:\\资料"]);
    Offer::with(&[(CF_HDROP.0, -1, &list)]).into()
}

fn described(data: &IDataObject) -> (i32, String, String) {
    let format = data::format(CFSTR_DROPDESCRIPTION);
    let request = data::request(format, -1, 1);
    let medium = data::Medium::get(data, &request).unwrap();
    let bytes = medium.memory().unwrap();
    assert!(bytes.len() >= size_of::<DROPDESCRIPTION>());
    // SAFETY: as long as the structure, which holds only numbers.
    let read: DROPDESCRIPTION = unsafe { std::ptr::read_unaligned(bytes.as_ptr().cast()) };
    let text = |units: &[u16]| {
        let end = units.iter().position(|&unit| unit == 0).unwrap();
        String::from_utf16(&units[..end]).unwrap()
    };
    // Packed, so the texts are copied out first.
    let (message, insert) = (read.szMessage, read.szInsert);
    (read.r#type.0, text(&message), text(&insert))
}

#[test]
fn the_interface_hears_where_the_drag_is_and_decides() {
    let folder = Folder::new("drag-over");
    let scene = Scene::new(&folder);
    let data = files();
    // Left from an earlier drag.
    scene.answer(Some(TransferEffect::Copy));
    scene.enter(&data, 1 | 2, MK_RBUTTON);
    assert_eq!(scene.over(30), 0);
    let told = scene.until(DragPhase::Over);
    assert_eq!(told[0].phase, DragPhase::Enter);
    assert_eq!(told[0].paths, ["C:\\a.txt", "D:\\资料"]);
    assert_eq!(
        told[0].allowed,
        [TransferEffect::Copy, TransferEffect::Move]
    );
    assert!(told[0].right_button && !told[0].without_paths && !told[0].ctrl);
    // SAFETY: a plain call.
    let scale = f64::from(unsafe { GetDpiForWindow(scene.window) }) / 96.0;
    assert_eq!((told[0].x, told[0].y), (30.0 / scale, 20.0 / scale));
    assert_eq!(told[1].phase, DragPhase::Over);
    assert!(told[1].paths.is_empty() && told[1].ctrl && told[1].right_button);

    scene.answer(Some(TransferEffect::Move));
    assert_eq!(scene.over(30), 2);
    assert_eq!(
        described(&data),
        (2, "Move to %1".to_owned(), "资料".to_owned())
    );
    // The source does not permit it.
    scene.answer(Some(TransferEffect::Link));
    assert_eq!(scene.over(30), 0);
    scene.answer(None);
    assert_eq!(scene.over(30), 0);

    // SAFETY: a plain call.
    unsafe { scene.target.DragLeave() }.unwrap();
    let told = scene.until(DragPhase::Leave);
    assert_eq!(told.last().unwrap().phase, DragPhase::Leave);
    assert_eq!(told.len(), 3, "nothing has moved");
    assert_eq!(described(&data).0, -1);
}

#[test]
fn movements_do_not_pile_up() {
    let folder = Folder::new("drag-many");
    let scene = Scene::new(&folder);
    scene.enter(&files(), ANY, MODIFIERKEYS_FLAGS(0));
    let start = Instant::now();
    let mut x = 0;
    while start.elapsed() < Duration::from_millis(200) {
        x += 1;
        scene.over(x % 300);
    }
    // The last place always arrives.
    std::thread::sleep(MOVE_EVERY);
    scene.over(299);
    // SAFETY: a plain call.
    unsafe { scene.target.DragLeave() }.unwrap();
    let told = scene.until(DragPhase::Leave);
    assert!((3..=29).contains(&told.len()), "{} of {x}", told.len());
    let last = &told[told.len() - 2];
    // SAFETY: a plain call.
    let scale = f64::from(unsafe { GetDpiForWindow(scene.window) }) / 96.0;
    assert_eq!((last.phase, last.x), (DragPhase::Over, 299.0 / scale));
}

#[test]
fn the_source_of_a_move_deletes_nothing() {
    let folder = Folder::new("drag-move");
    let scene = Scene::new(&folder);
    let data = files();
    let number = |name| data::number(&data, data::format(name));

    scene.enter(&data, ANY, MODIFIERKEYS_FLAGS(0));
    scene.answer(Some(TransferEffect::Copy));
    assert_eq!(scene.drop(&data), 1);
    assert_eq!(number(CFSTR_PERFORMEDDROPEFFECT), None);

    scene.enter(&data, ANY, MODIFIERKEYS_FLAGS(0));
    scene.answer(Some(TransferEffect::Move));
    assert_eq!(scene.drop(&data), 0);
    assert_eq!(number(CFSTR_PERFORMEDDROPEFFECT), Some(0));
    let told = scene.until(DragPhase::Drop);
    assert_eq!(told.last().unwrap().paths.len(), 2);
    // What a drag of our own answers then.
    assert_eq!(done(&data, DROPEFFECT_NONE), Some(TransferEffect::Move));

    // A refused drop is a leave.
    scene.enter(&data, ANY, MODIFIERKEYS_FLAGS(0));
    assert_eq!(scene.drop(&data), 0);
    let told = scene.until(DragPhase::Leave);
    assert_eq!(told.last().unwrap().phase, DragPhase::Leave);
}

#[test]
fn files_without_a_path_are_fetched_within_the_drop() {
    let folder = Folder::new("drag-virtual");
    let scene = Scene::new(&folder);
    let contents = data::format(CFSTR_FILECONTENTS);
    let list = group(&[entry("附件.txt", Some(2), false)]);
    let data: IDataObject = Offer::with(&[
        (data::format(CFSTR_FILEDESCRIPTORW), -1, &list),
        (contents, 0, b"ab"),
    ])
    .into();
    let told = scene.enter(&data, 1, MODIFIERKEYS_FLAGS(0));
    assert!(told[0].without_paths);
    scene.answer(Some(TransferEffect::Copy));
    // The source has no asynchronous operation, so all is there when the drop returns.
    assert_eq!(scene.drop(&data), 1);

    let ask = |receive| {
        let from = ReceiveFrom::Drop;
        scene
            .context
            .call::<Receive>(ReceiveFiles { receive, from })
    };
    ask(5).unwrap();
    let received = scene.events.next::<Received>(|received| received.finished);
    assert_eq!((received.receive, received.error), (5, None));
    assert_eq!(std::fs::read(&received.paths[0]).unwrap(), b"ab");
    assert!(received.paths[0].ends_with("附件.txt"));
    // Each drop is fetched once.
    assert_eq!(ask(6).unwrap_err().code, gf_contracts::ErrorCode::NotFound);

    scene.runtime.stop();
    assert!(!std::path::Path::new(&received.paths[0]).exists());
}

#[test]
fn a_source_that_can_wait_does_not_hold_up_the_drop() {
    let folder = Folder::new("drag-later");
    let scene = Scene::new(&folder);
    let list = group(&[entry("附件.txt", None, false)]);
    let ended = Arc::new(AtomicU32::new(0));
    let data: IDataObject = Offer {
        after_drop: Some(ended.clone()),
        ..Offer::with(&[
            (data::format(CFSTR_FILEDESCRIPTORW), -1, &list),
            (data::format(CFSTR_FILECONTENTS), 0, b"ab"),
        ])
    }
    .into();
    scene.enter(&data, 1, MODIFIERKEYS_FLAGS(0));
    scene.answer(Some(TransferEffect::Copy));
    assert_eq!(scene.drop(&data), 1);
    // The source is on this thread, which has not handled a message since the drop.
    let (receive, from) = (1, ReceiveFrom::Drop);
    scene
        .context
        .call::<Receive>(ReceiveFiles { receive, from })
        .unwrap();
    assert!(scene.events.of::<Received>().iter().all(|r| !r.finished));

    let start = Instant::now();
    while ended.load(Ordering::Relaxed) == 0 {
        assert!(start.elapsed() < Duration::from_secs(10));
        pump();
    }
    let received = scene.events.next::<Received>(|received| received.finished);
    assert_eq!(received.error, None);
    assert_eq!(std::fs::read(&received.paths[0]).unwrap(), b"ab");
}

/// The source keeps its data until it hears of the end.
#[test]
fn a_source_hears_of_the_end_also_when_nothing_can_be_fetched() {
    let folder = Folder::new("drag-failed");
    let scene = Scene::new(&folder);
    // In the place of the folder that would receive the files.
    folder.file("received", b"");
    let ended = Arc::new(AtomicU32::new(0));
    let list = group(&[entry("附件.txt", None, false)]);
    let data: IDataObject = Offer {
        after_drop: Some(ended.clone()),
        ..Offer::with(&[(data::format(CFSTR_FILEDESCRIPTORW), -1, &list)])
    }
    .into();
    scene.enter(&data, 1, MODIFIERKEYS_FLAGS(0));
    scene.answer(Some(TransferEffect::Copy));
    assert_eq!(scene.drop(&data), 1);
    let start = Instant::now();
    while ended.load(Ordering::Relaxed) == 0 {
        assert!(start.elapsed() < Duration::from_secs(10));
        pump();
    }
    let (receive, from) = (1, ReceiveFrom::Drop);
    let ask = ReceiveFiles { receive, from };
    scene.context.call::<Receive>(ask).unwrap();
    let received = scene.events.next::<Received>(|received| received.finished);
    assert!(received.error.is_some());
}

/// How many hold a target. A window it is registered for is one of them.
fn holders(target: &IDropTarget) -> u32 {
    let raw = target.as_raw();
    // SAFETY: every COM object begins with these; the two calls cancel each other out.
    unsafe {
        let calls = &**raw.cast::<*const windows::core::IUnknown_Vtbl>();
        (calls.AddRef)(raw);
        (calls.Release)(raw)
    }
}

#[test]
fn windows_inside_the_window_are_taken_over_each_time() {
    let folder = Folder::new("drag-windows");
    let scene = Scene::new(&folder);
    let inner = window(Some(scene.window));
    let foreign: IDropTarget =
        Target::new(scene.drops.0.clone(), &scene.context, scene.window).into();
    // What WebView2 registers for itself.
    // SAFETY: plain calls, here and below.
    unsafe { RegisterDragDrop(inner, &foreign) }.unwrap();

    let native = scene.window.0 as isize;
    scene.drops.accept(&scene.context, native).unwrap();
    let later = window(Some(inner));
    // SAFETY: as above. WebView2 takes its window back.
    unsafe { RevokeDragDrop(inner).and_then(|()| RegisterDragDrop(inner, &foreign)) }.unwrap();
    assert!(holders(&foreign) > 1);
    scene.drops.accept(&scene.context, native).unwrap();
    assert_eq!(holders(&foreign), 1);
    let known = TARGETS.with_borrow(|targets| targets[&native].1.clone());
    assert_eq!(known, [scene.window, inner, later].map(|w| w.0 as isize));
    // SAFETY: as above. Taken: nobody else can register.
    assert!(unsafe { RegisterDragDrop(inner, &foreign) }.is_err());

    Drops::refuse(native);
    // SAFETY: as above.
    unsafe { RevokeDragDrop(inner) }.unwrap_err();
    assert!(TARGETS.with_borrow(|targets| targets.is_empty()));
}

#[test]
fn a_window_that_windows_refuses_is_reported() {
    let folder = Folder::new("drag-refused");
    let scene = Scene::new(&folder);
    let inner = window(Some(scene.window));
    let [outer, inner] = [scene.window, inner].map(|window| window.0 as isize);
    let mut windows = vec![outer, inner];
    let refuses = |window: HWND| match window.0 as isize == inner {
        true => Err(E_OUTOFMEMORY.into()),
        false => Ok(()),
    };
    let error = keep_registered(&mut windows, refuses).unwrap_err();
    assert!(error.os_code.is_some(), "{error:?}");
    // The others work.
    assert_eq!(windows, [outer]);
    // A window that is gone in the meantime needs nothing.
    let gone = window(None);
    // SAFETY: a plain call.
    unsafe { DestroyWindow(gone) }.unwrap();
    scene.drops.accept(&scene.context, gone.0 as isize).unwrap();
}

#[test]
fn text_is_fetched_like_a_file() {
    let folder = Folder::new("drag-text");
    let scene = Scene::new(&folder);
    let text: Vec<u8> = "一段文字\0"
        .encode_utf16()
        .flat_map(u16::to_le_bytes)
        .collect();
    let data: IDataObject = Offer::with(&[(CF_UNICODETEXT.0, -1, &text)]).into();
    let told = scene.enter(&data, 1, MODIFIERKEYS_FLAGS(0));
    assert!(told[0].without_paths && told[0].paths.is_empty());
    scene.answer(Some(TransferEffect::Copy));
    assert_eq!(scene.drop(&data), 1);
    let path = scene.received(1);
    assert_eq!(std::fs::read_to_string(path).unwrap(), "一段文字");
}

/// Programs for archives do this: they unpack, answer with the paths, and delete everything
/// when the drop has returned.
#[test]
fn files_that_go_after_the_drop_are_copied_within_it() {
    let folder = Folder::new("drag-archive");
    let scene = Scene::new(&folder);
    let unpacked = Folder::new("drag-unpacked");
    let file = unpacked.file("归档\\内\\a.txt", b"unpacked");
    std::fs::write(format!("{}:Zone.Identifier", file.display()), "ZoneId=3").unwrap();
    let top = unpacked.path().join("归档");
    let list = file_list(&[top.to_str().unwrap()]);
    let offer = |more: &[(u16, i32, &[u8])]| -> IDataObject {
        Offer::with(&[&[(CF_HDROP.0, -1, &list[..])], more].concat()).into()
    };
    let data = offer(&[]);
    let told = scene.enter(&data, ANY, MODIFIERKEYS_FLAGS(0));
    assert!(told[0].without_paths && told[0].paths.is_empty());
    scene.answer(Some(TransferEffect::Copy));
    assert_eq!(scene.drop(&data), 1);
    drop(unpacked);
    assert!(!top.exists());
    let path = scene.received(1);
    let copy = std::path::Path::new(&path).join("内\\a.txt");
    assert_eq!(std::fs::read(&copy).unwrap(), b"unpacked");
    // Windows goes on warning before something from the internet runs.
    let mark = std::fs::read_to_string(format!("{}:Zone.Identifier", copy.display()));
    assert!(on_wine() || mark.unwrap() == "ZoneId=3");

    // The folder of a file manager keeps its files.
    let data = offer(&[(data::format(CFSTR_SHELLIDLIST), -1, b"x")]);
    let told = scene.enter(&data, ANY, MODIFIERKEYS_FLAGS(0));
    assert_eq!(told[0].paths, [top.to_str().unwrap()]);
}

#[test]
fn only_what_lies_in_the_temporary_folder_can_pass() {
    let data: IDataObject = Offer::default().into();
    let temporary = path_text(crate::items::tests::temp_dir());
    let temporary = temporary.trim_end_matches('\\');
    let passing = |path: String| is_passing(&data, &[path]);
    assert!(passing(format!("{}\\7z1\\a", temporary.to_uppercase())));
    assert!(!passing(format!("{temporary}2\\a")));
    assert!(!passing("D:\\资料\\a".into()));
}

/// The window that a drag comes from would have to give out its own list.
#[test]
fn a_drag_of_our_own_is_not_asked_for_its_paths() {
    let folder = Folder::new("drag-own");
    let scene = Scene::new(&folder);
    let own = Own::new(&scene.drops.0, vec!["C:\\own.txt".into()]);
    let told = scene.enter(&files(), ANY, MODIFIERKEYS_FLAGS(0));
    assert_eq!(told[0].paths, ["C:\\own.txt"]);
    drop(own);
    let told = scene.enter(&files(), ANY, MODIFIERKEYS_FLAGS(0));
    assert_eq!(told[0].paths.len(), 2);
}

/// Nobody hears of a drag that has left before its contents were known, and the next one is
/// not held up.
#[test]
fn a_slow_source_holds_up_neither_the_window_nor_the_next_drag() {
    let folder = Folder::new("drag-slow");
    let scene = Scene::new(&folder);
    let limit = Duration::from_millis(100);
    let blocked = Arc::new(Mutex::new(()));
    let block = blocked.lock().unwrap();
    // An application that has a thread of its own and does not answer.
    let (send, slow) = mpsc::channel();
    let waiting = blocked.clone();
    let source = std::thread::spawn(move || {
        let _apartment = Apartment::enter().unwrap();
        let data: IDataObject = Offer::with(&[(CF_HDROP.0, -1, &file_list(&["C:\\slow"]))]).into();
        send.send(Passed::new(&data).unwrap()).unwrap();
        drop(waiting.lock().unwrap());
        let start = Instant::now();
        while start.elapsed() < Duration::from_millis(300) {
            pump();
        }
    });
    let data = slow.recv().unwrap().take().unwrap();
    let mut effect = DROPEFFECT(ANY);
    let keys = MODIFIERKEYS_FLAGS(0);
    let start = Instant::now();
    // SAFETY: plain calls, here and below.
    unsafe {
        scene
            .target
            .DragEnter(&data, keys, scene.at(30, 20), &mut effect)
    }
    .unwrap();
    scene.answer(Some(TransferEffect::Copy));
    assert_eq!(scene.over(30), 0, "the answer cannot be about this one");
    assert!(start.elapsed() < limit, "{:?}", start.elapsed());
    // SAFETY: as above.
    unsafe { scene.target.DragLeave() }.unwrap();

    let told = scene.enter(&files(), ANY, keys);
    assert_eq!(told[0].paths[0], "C:\\a.txt");
    drop(block);
    source.join().unwrap();
    std::thread::sleep(Duration::from_millis(50));
    assert!(
        scene
            .told()
            .iter()
            .all(|over| over.phase != DragPhase::Leave)
    );
    assert_eq!(scene.told().len(), 1);
}

#[test]
fn entering_and_dropping_take_no_longer_with_many_files() {
    let folder = Folder::new("drag-count");
    let scene = Scene::new(&folder);
    for count in [1_000, 10_000, 100_000] {
        let paths: Vec<_> = (0..count)
            .map(|number| {
                format!("D:\\资料\\2026\\照片与视频\\一个较长的文件名称 {number:06}.jpeg")
            })
            .collect();
        // Of a source with a thread of its own, like every other application.
        let list = file_list(&paths.iter().map(String::as_str).collect::<Vec<_>>());
        let (send, sent) = mpsc::channel();
        let (end, ended) = mpsc::channel::<()>();
        let source = std::thread::spawn(move || {
            let _apartment = Apartment::enter().unwrap();
            let data: IDataObject = Offer::with(&[(CF_HDROP.0, -1, &list)]).into();
            send.send(Passed::new(&data).unwrap()).unwrap();
            while ended.try_recv() == Err(mpsc::TryRecvError::Empty) {
                pump();
            }
        });
        let data = sent.recv().unwrap().take().unwrap();
        scene.events.forget();
        let (mut effect, keys) = (DROPEFFECT(ANY), MODIFIERKEYS_FLAGS(0));
        let start = Instant::now();
        // SAFETY: a plain call.
        unsafe {
            scene
                .target
                .DragEnter(&data, keys, scene.at(30, 20), &mut effect)
        }
        .unwrap();
        let entering = start.elapsed();
        let told = scene.until(DragPhase::Enter);
        let reading = start.elapsed();
        assert_eq!(told[0].paths.len(), count);
        scene.answer(Some(TransferEffect::Copy));
        let start = Instant::now();
        assert_eq!(scene.drop(&data), 1);
        let dropping = start.elapsed();
        let told = scene.until(DragPhase::Drop);
        assert_eq!(told.last().unwrap().paths.len(), count);
        println!("{count} files: enter {entering:?}, drop {dropping:?}, known after {reading:?}");
        // The goal is 8 ms on a computer that has nothing else to do.
        assert!(entering.max(dropping) < Duration::from_millis(100));
        drop(end);
        source.join().unwrap();
    }
}
