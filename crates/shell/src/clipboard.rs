//! The clipboard. One thread owns what GoodFiles puts there and hears about every change. What
//! other applications offer is read on threads of their own, because reading waits for them.

use crate::data::{self, Places};
use crate::items;
use crate::sta::Apartment;
use gf_contracts::shell::{
    ClipboardFiles, ClipboardText, FinishPaste, GetClipboardFiles, PasteFinished, SetClipboard,
    SetClipboardFiles, SetClipboardText, TransferEffect,
};
use gf_contracts::{Empty, ErrorCode};
use gf_runtime::{Builder, Context, Result, WeakContext};
use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::ffi::c_void;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, OnceLock, PoisonError, Weak, mpsc};
use std::time::{Duration, Instant};
use windows::Win32::Foundation::{GlobalFree, HANDLE, HWND, LPARAM, S_OK, WPARAM};
use windows::Win32::System::Com::IDataObject;
use windows::Win32::System::DataExchange::{
    AddClipboardFormatListener, CloseClipboard, EmptyClipboard, GetClipboardSequenceNumber,
    OpenClipboard, SetClipboardData,
};
use windows::Win32::System::Ole::{
    CF_HDROP, CF_UNICODETEXT, DROPEFFECT, DROPEFFECT_COPY, DROPEFFECT_LINK, DROPEFFECT_MOVE,
    DROPEFFECT_NONE, OleFlushClipboard, OleGetClipboard, OleSetClipboard,
};
use windows::Win32::UI::Shell::{
    CFSTR_PASTESUCCEEDED, CFSTR_PERFORMEDDROPEFFECT, CFSTR_PREFERREDDROPEFFECT,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DestroyWindow, DispatchMessageW, GetMessageW, HWND_MESSAGE, MSG,
    MWMO_INPUTAVAILABLE, MsgWaitForMultipleObjectsEx, PM_REMOVE, PeekMessageW, PostMessageW,
    PostQuitMessage, QS_ALLINPUT, TranslateMessage, WINDOW_EX_STYLE, WINDOW_STYLE, WM_APP,
    WM_CLIPBOARDUPDATE, WM_QUIT,
};
use windows::core::{HRESULT, Interface, w};

/// An application that does not answer this long is not waited for.
const PATIENCE: Duration = Duration::from_secs(2);
/// Threads that may wait for applications that do not answer.
const MAX_READERS: usize = 8;
/// Pauses in milliseconds between attempts to read something new while somebody holds the clipboard. A change
/// ends them, and whoever asks in the meantime makes an attempt as well.
const AGAIN: [u64; 8] = [300, 600, 1200, 2500, 5000, 10_000, 20_000, 30_000];
/// Of more files than this, only the paths stay on the clipboard after the end. Windows makes
/// all other formats file by file, which can take longer than the end of the process may.
const MANY: usize = 1000;
/// The process may take a second to end.
const TO_KEEP: Duration = Duration::from_millis(900);

/// More files than this are not offered to the interface. All paths go to it in one message, on
/// the thread of the window, which keys and pictures would wait for. To be lifted once messages
/// carry a number instead of the paths.
const MOST: usize = 10_000;

const NOTHING: ClipboardFiles = ClipboardFiles {
    version: 0,
    paths: Vec::new(),
    effect: TransferEffect::Copy,
    content: None,
};

#[derive(Default)]
pub struct Clipboard {
    owner: OnceLock<Owner>,
    known: Arc<Known>,
    readers: Arc<AtomicUsize>,
    /// A change has been noticed and is not being read yet.
    expected: AtomicBool,
}

#[derive(Default)]
struct Known {
    state: Mutex<State>,
    /// A reading has ended.
    news: Condvar,
}

#[derive(Default)]
struct State {
    /// What was read last, so that asking again costs nothing. A failure is not kept.
    files: Option<ClipboardFiles>,
    /// Version that a thread is reading now.
    reading: Option<u32>,
}

impl Known {
    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

pub fn register(clipboard: &Arc<Clipboard>, builder: &mut Builder) {
    let this = clipboard.clone();
    builder.command::<GetClipboardFiles>(move |_, _| this.current());

    let this = clipboard.clone();
    builder.command::<SetClipboardFiles>(move |context, params: SetClipboard| {
        let paths = items::paths(context, &params.items)?;
        let kept = context.clone();
        let (places, paths) = crate::sta::run(move || {
            let places = Places::find(&paths, || !kept.window_closed())?;
            Ok((places, paths))
        })?;
        this.owner()?
            .run(move |_| set_files(&places, paths, params.effect))?;
        Ok(Empty {})
    });

    let this = clipboard.clone();
    builder.command::<SetClipboardText>(move |_, params: ClipboardText| {
        this.owner()?
            .run(move |window| set_text(window, &params.text))?;
        Ok(Empty {})
    });

    let this = clipboard.clone();
    builder.command::<FinishPaste>(move |_, params| this.finish(params).map(|()| Empty {}));
}

/// Changes with every new content, whoever sets it.
pub fn version() -> u32 {
    // SAFETY: a plain call.
    unsafe { GetClipboardSequenceNumber() }
}

impl Clipboard {
    /// Returns at once: it is called on the thread of the first window.
    pub fn start(self: &Arc<Self>, context: &Context) {
        let (this, context) = (Arc::downgrade(self), context.downgrade());
        let owner = Owner::start(move || {
            let expected = this
                .upgrade()
                .map(|this| this.expected.swap(true, Ordering::AcqRel));
            if expected != Some(false) {
                return;
            }
            let (this, context) = (this.clone(), context.clone());
            std::thread::spawn(move || Self::follow(&this, &context));
        });
        let _ = self.owner.set(owner);
    }

    /// What GoodFiles put on the clipboard stays there after the process has ended.
    pub fn stop(&self) {
        if let Some(owner) = self.owner.get() {
            let _ = owner.run_within(TO_KEEP, |window| {
                keep_after_end(window);
                Ok(())
            });
            owner.end();
        }
    }

    fn owner(&self) -> Result<&Owner> {
        self.owner.get().ok_or(ErrorCode::Unavailable.into())
    }

    fn current(&self) -> Result<ClipboardFiles> {
        let until = Instant::now() + PATIENCE;
        loop {
            let version = version();
            let files = self.contents_of(version, until);
            if files.is_ok() || version == self::version() || Instant::now() >= until {
                return files;
            }
        }
    }

    /// Announces the contents after a change, also when they can only be read later: somebody
    /// may hold the clipboard, or the application that filled it is slow.
    fn follow(this: &Weak<Self>, context: &WeakContext) {
        let Some(clipboard) = this.upgrade() else {
            return;
        };
        clipboard.expected.store(false, Ordering::Release);
        drop(clipboard);
        let version = version();
        let mut told = false;
        for pause in AGAIN.map(Some).into_iter().chain([None]) {
            let (Some(this), Some(context)) = (this.upgrade(), context.upgrade()) else {
                return;
            };
            let files = this.contents_of(version, Instant::now() + PATIENCE);
            // The next notice brings what has come since then.
            if version != self::version() {
                return;
            }
            match files {
                Ok(files) => return context.emit(files),
                // What was there before is gone in any case.
                Err(_) if !told => context.emit(ClipboardFiles { version, ..NOTHING }),
                Err(_) => (),
            }
            told = true;
            drop((this, context));
            std::thread::sleep(Duration::from_millis(pause.unwrap_or_default()));
            if version != self::version() {
                return;
            }
        }
    }

    /// Something that is being read already is not asked for again, and the answer of a slow
    /// application is there for the next one who asks.
    fn contents_of(&self, version: u32, until: Instant) -> Result<ClipboardFiles> {
        let mut state = self.known.state();
        let mut begun = false;
        loop {
            if let Some(files) = state.files.as_ref().filter(|it| it.version == version) {
                return Ok(files.clone());
            }
            if state.reading != Some(version) {
                if begun {
                    return Err(ErrorCode::Unavailable.into());
                }
                let leave = self.enter()?;
                state.reading = Some(version);
                let known = self.known.clone();
                std::thread::spawn(move || {
                    let _leave = leave;
                    let mut done = Done(known, version, None);
                    done.2 = Apartment::enter().ok().and_then(|_apartment| read(version));
                });
            }
            begun = true;
            let left = until.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Err(ErrorCode::Unavailable.into());
            }
            let waited = self.known.news.wait_timeout(state, left);
            state = waited.unwrap_or_else(PoisonError::into_inner).0;
        }
    }

    /// One more thread that may wait for another application.
    fn enter(&self) -> Result<Leave> {
        let before = self.readers.fetch_add(1, Ordering::AcqRel);
        let leave = Leave(self.readers.clone());
        if before >= MAX_READERS {
            return Err(ErrorCode::Unavailable.into());
        }
        Ok(leave)
    }

    /// Runs a task that may wait for another application, which does not hold up anything here.
    fn aside<T: Send + 'static>(
        &self,
        limit: Duration,
        task: impl FnOnce() -> Result<T> + Send + 'static,
    ) -> Result<T> {
        let leave = self.enter()?;
        let (send, answer) = mpsc::channel();
        std::thread::spawn(move || {
            let _leave = leave;
            let _ = send.send(Apartment::enter().and_then(|_apartment| task()));
        });
        answer
            .recv_timeout(limit)
            .unwrap_or_else(|_| Err(ErrorCode::Unavailable.into()))
    }

    fn finish(&self, paste: PasteFinished) -> Result<()> {
        if paste.effect != TransferEffect::Move || version() != paste.version {
            return Ok(());
        }
        // The files are pasted whether or not the other application hears of it.
        let _ = self.aside(PATIENCE, move || {
            let _turn = Turn::take();
            if let Some(data) = contents()
                && version() == paste.version
            {
                tell_moved(&data);
            }
            Ok(())
        });
        self.owner()?
            .run(move |window| empty(window, paste.version))
    }
}

/// Leaves what somebody has copied since this version, also just now.
fn empty(window: HWND, version: u32) -> Result<()> {
    let _open = Open::try_now(window)?;
    if self::version() == version {
        // SAFETY: the clipboard is open.
        unsafe { EmptyClipboard() }.map_err(|cause| items::error(&cause))?;
    }
    Ok(())
}

/// Counts a thread for as long as it lives.
struct Leave(Arc<AtomicUsize>);

impl Drop for Leave {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::AcqRel);
    }
}

/// Ends the reading of a version with what was found, also when the thread panics.
struct Done(Arc<Known>, u32, Option<ClipboardFiles>);

impl Drop for Done {
    fn drop(&mut self) {
        let mut state = self.0.state();
        if state.reading == Some(self.1) {
            state.reading = None;
        }
        // One that a later reading has overtaken would replace newer contents.
        if let Some(files) = self.2.take().filter(|files| files.version == version()) {
            state.files = Some(files);
        }
        drop(state);
        self.0.news.notify_all();
    }
}

/// Files that were cut are where they belong now. The source removes them from its view, and it
/// has nothing to delete: a move of its own would be reported as `DROPEFFECT_MOVE`.
pub fn tell_moved(data: &IDataObject) {
    let _ = data::set_effect(data, CFSTR_PERFORMEDDROPEFFECT, DROPEFFECT_NONE);
    let _ = data::set_effect(data, CFSTR_PASTESUCCEEDED, DROPEFFECT_MOVE);
}

/// `None` when nobody lets go of the clipboard.
pub fn contents() -> Option<IDataObject> {
    // SAFETY: a plain call.
    patiently(|| unsafe { OleGetClipboard() }).ok()
}

/// Held while something is read. OLE opens the clipboard without a window, and Windows then
/// takes two threads of a process for the same reader: the first one to finish would close the
/// clipboard for the other one, and leave it open for good.
pub struct Turn(());

static TAKEN: Mutex<bool> = Mutex::new(false);
static RETURNED: Condvar = Condvar::new();

impl Turn {
    /// Waits for the reader before, but not for one that hangs in another application.
    pub fn take() -> Self {
        let taken = TAKEN.lock().unwrap_or_else(|e| e.into_inner());
        let mut taken = RETURNED
            .wait_timeout_while(taken, Duration::from_secs(1), |taken| *taken)
            .unwrap_or_else(|e| e.into_inner())
            .0;
        *taken = true;
        Self(())
    }
}

impl Drop for Turn {
    fn drop(&mut self) {
        *TAKEN.lock().unwrap_or_else(|e| e.into_inner()) = false;
        RETURNED.notify_one();
    }
}

/// `None` when the contents cannot be had now, or are of another version.
fn read(version: u32) -> Option<ClipboardFiles> {
    let _turn = Turn::take();
    let data = contents()?;
    let paths = data::paths(&data).ok()?;
    let files = ClipboardFiles {
        version,
        effect: data::preferred(&data).ok()?,
        content: if paths.is_empty() {
            data::content(&data)
        } else {
            None
        },
        paths: if few_enough(&paths) {
            paths
        } else {
            Vec::new()
        },
    };
    (version == self::version()).then_some(files)
}

/// Whether the interface hears of these files, see [`MOST`].
pub fn few_enough(paths: &[String]) -> bool {
    paths.len() <= MOST
}

/// Only one application at a time can open the clipboard, usually for a few milliseconds.
fn patiently<T>(mut attempt: impl FnMut() -> windows::core::Result<T>) -> Result<T> {
    let mut left = 20;
    loop {
        match attempt() {
            Ok(value) => return Ok(value),
            Err(_) if left > 0 => {
                left -= 1;
                pause();
            }
            Err(_) => return Err(ErrorCode::Unavailable.into()),
        }
    }
}

/// Waits for 15 ms and answers calls in the meantime: whoever has the clipboard open may be
/// waiting for something that this thread offers there.
fn pause() {
    let until = Instant::now() + Duration::from_millis(15);
    let mut message = MSG::default();
    loop {
        // SAFETY: plain calls; `message` outlives them.
        while unsafe { PeekMessageW(&mut message, None, 0, 0, PM_REMOVE) }.as_bool() {
            if message.message == WM_QUIT {
                // SAFETY: as above. Meant for the main loop of the thread.
                unsafe { PostQuitMessage(message.wParam.0 as i32) };
                return;
            }
            handle(&message);
        }
        let left = until.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return;
        }
        // SAFETY: as above.
        unsafe {
            MsgWaitForMultipleObjectsEx(
                None,
                left.as_millis() as u32 + 1,
                QS_ALLINPUT,
                MWMO_INPUTAVAILABLE,
            );
        }
    }
}

thread_local! {
    /// A notice has arrived, perhaps in the middle of something else.
    static CHANGED: Cell<bool> = const { Cell::new(false) };
}

fn handle(message: &MSG) {
    if message.message == WM_CLIPBOARDUPDATE {
        CHANGED.set(true);
    }
    // SAFETY: plain calls with a message that has just arrived.
    unsafe {
        let _ = TranslateMessage(message);
        DispatchMessageW(message);
    }
}

struct Open(());

impl Open {
    fn try_now(window: HWND) -> Result<Self> {
        // SAFETY: a plain call; `drop` closes the clipboard again.
        patiently(|| unsafe { OpenClipboard(Some(window)) }).map(|()| Self(()))
    }
}

impl Drop for Open {
    fn drop(&mut self) {
        // SAFETY: opened by `try_now`.
        let _ = unsafe { CloseClipboard() };
    }
}

thread_local! {
    static OFFERED: RefCell<Option<Offered>> = const { RefCell::new(None) };
}

/// What GoodFiles has put on the clipboard. Its formats are made when somebody asks.
struct Offered {
    data: IDataObject,
    paths: Vec<PathBuf>,
    preferred: DROPEFFECT,
}

fn set_files(places: &Places, paths: Vec<PathBuf>, effect: TransferEffect) -> Result<()> {
    let data = places.data_object()?;
    let preferred = match effect {
        // What File Explorer writes: paste a copy, or a shortcut if the person wants one.
        TransferEffect::Copy => DROPEFFECT_COPY | DROPEFFECT_LINK,
        TransferEffect::Move => DROPEFFECT_MOVE,
        TransferEffect::Link => DROPEFFECT_LINK,
    };
    set_preferred(&data, preferred)?;
    offer(Offered {
        data,
        paths,
        preferred,
    })
}

fn offer(offered: Offered) -> Result<()> {
    // SAFETY: this thread lives until the end and handles the requests for the formats.
    patiently(|| unsafe { OleSetClipboard(&offered.data) })?;
    OFFERED.set(Some(offered));
    Ok(())
}

fn set_preferred(data: &IDataObject, effect: DROPEFFECT) -> Result<()> {
    data::set_effect(data, CFSTR_PREFERREDDROPEFFECT, effect).map_err(|cause| items::error(&cause))
}

fn set_text(window: HWND, text: &str) -> Result<()> {
    let bytes: Vec<u8> = text
        .encode_utf16()
        .chain([0])
        .flat_map(u16::to_le_bytes)
        .collect();
    fill(window, &[(CF_UNICODETEXT.0, bytes)])
}

/// Replaces the contents with bytes that need this process no longer.
fn fill(window: HWND, formats: &[(u16, Vec<u8>)]) -> Result<()> {
    let _open = Open::try_now(window)?;
    // SAFETY: the clipboard is open.
    unsafe { EmptyClipboard() }.map_err(|cause| items::error(&cause))?;
    for (format, bytes) in formats {
        let memory = data::global(bytes).map_err(|cause| items::error(&cause))?;
        // SAFETY: as above. When it takes the memory, that belongs to it.
        unsafe { SetClipboardData((*format).into(), Some(HANDLE(memory.0))) }.map_err(|cause| {
            // SAFETY: the clipboard did not take it.
            let _ = unsafe { GlobalFree(Some(memory)) };
            items::error(&cause)
        })?;
    }
    Ok(())
}

fn keep_after_end(window: HWND) {
    let Some(offered) = OFFERED.take().filter(|offered| is_current(&offered.data)) else {
        return;
    };
    if offered.paths.len() <= MANY {
        // SAFETY: a plain call.
        let _ = unsafe { OleFlushClipboard() };
        return;
    }
    let preferred = offered.preferred.0.to_le_bytes().to_vec();
    let formats = [
        (CF_HDROP.0, data::list(&offered.paths)),
        (data::format(CFSTR_PREFERREDDROPEFFECT), preferred),
    ];
    let _ = fill(window, &formats);
}

/// Whether nobody else has filled the clipboard since then.
fn is_current(data: &IDataObject) -> bool {
    // The function of the same name in `windows` takes the answer "no", `S_FALSE`, for success
    // and passes nothing on.
    #[link(name = "ole32")]
    unsafe extern "system" {
        fn OleIsCurrentClipboard(data: *mut c_void) -> HRESULT;
    }
    // SAFETY: a plain call; the object lives until it returns.
    unsafe { OleIsCurrentClipboard(data.as_raw()) == S_OK }
}

type Task = Box<dyn FnOnce(HWND) + Send>;

/// The thread that owns what GoodFiles puts on the clipboard.
struct Owner {
    /// Set as soon as the thread takes tasks. Those that come before wait in the list.
    window: Arc<OnceLock<isize>>,
    tasks: Arc<Tasks>,
}

/// `None` when the thread has ended, or could not begin.
struct Tasks(Mutex<Option<VecDeque<Task>>>);

impl Tasks {
    fn list(&self) -> MutexGuard<'_, Option<VecDeque<Task>>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn work(&self, window: HWND) {
        loop {
            let task = self.list().as_mut().and_then(VecDeque::pop_front);
            let Some(task) = task else { return };
            task(window);
        }
    }
}

/// Whoever waits for a task then hears that it is not done.
struct Ended(Arc<Tasks>);

impl Drop for Ended {
    fn drop(&mut self) {
        let left = self.0.list().take();
        drop(left);
    }
}

impl Owner {
    /// Does not wait for the thread. `changed` is called there and must return at once.
    fn start(changed: impl Fn() + Send + 'static) -> Self {
        let tasks = Arc::new(Tasks(Mutex::new(Some(VecDeque::new()))));
        let ready = Arc::<OnceLock<isize>>::default();
        let owner = Self {
            window: ready.clone(),
            tasks: tasks.clone(),
        };
        let before = version();
        std::thread::spawn(move || {
            let ended = Ended(tasks);
            let Ok(_apartment) = Apartment::enter() else {
                return;
            };
            // SAFETY: a window that only receives messages; Windows posts them, so they arrive
            // in the loop below and the window needs no procedure of its own.
            unsafe {
                let Ok(window) = CreateWindowExW(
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
                ) else {
                    return;
                };
                let _ = AddClipboardFormatListener(window);
                // Nobody has told this window of what came before.
                if version() != before {
                    changed();
                }
                let _ = ready.set(window.0 as isize);
                ended.0.work(window);
                let mut message = MSG::default();
                while GetMessageW(&mut message, None, 0, 0).as_bool() {
                    handle(&message);
                    ended.0.work(window);
                    if CHANGED.take() {
                        changed();
                    }
                }
                OFFERED.take();
                let _ = DestroyWindow(window);
            }
        });
        owner
    }

    fn run<T: Send + 'static>(
        &self,
        task: impl FnOnce(HWND) -> Result<T> + Send + 'static,
    ) -> Result<T> {
        self.run_within(Duration::from_secs(5), task)
    }

    fn run_within<T: Send + 'static>(
        &self,
        limit: Duration,
        task: impl FnOnce(HWND) -> Result<T> + Send + 'static,
    ) -> Result<T> {
        let (send, answer) = mpsc::channel();
        self.push(Box::new(move |window| {
            let _ = send.send(task(window));
        }));
        answer
            .recv_timeout(limit)
            .unwrap_or_else(|_| Err(ErrorCode::Unavailable.into()))
    }

    fn push(&self, task: Task) {
        if let Some(tasks) = self.tasks.list().as_mut() {
            tasks.push_back(task);
        }
        // Without a window yet, the thread looks into the list before it waits for messages.
        let Some(&window) = self.window.get() else {
            return;
        };
        let window = HWND(window as *mut _);
        // SAFETY: wakes the loop of the thread; fails when that has ended.
        let _ = unsafe { PostMessageW(Some(window), WM_APP, WPARAM(0), LPARAM(0)) };
    }

    fn end(&self) {
        // SAFETY: runs on the thread whose loop ends.
        self.push(Box::new(|_| unsafe { PostQuitMessage(0) }));
    }
}

/// The clipboard is shared by all tests of this crate and by everything else in the session.
#[cfg(test)]
pub fn exclusive() -> MutexGuard<'static, ()> {
    static ONE: Mutex<()> = Mutex::new(());
    ONE.lock().unwrap_or_else(|e| e.into_inner())
}

#[cfg(test)]
mod tests;
