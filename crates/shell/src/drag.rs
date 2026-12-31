//! Drag and drop between GoodFiles and everything else, on the thread of each window.

use crate::clipboard::few_enough;
use crate::data::{self, Places};
use crate::language::Language;
use crate::receive::{Fetch, Passed, Receiver};
use crate::sta::Apartment;
use crate::{items, native, sta};
use gf_contracts::shell::{
    BeginDrag, BeginItemDrag, DragEnded, DragOver, DragPhase, DropTarget, SetDropTarget,
    TransferEffect,
};
use gf_contracts::{Empty, ErrorCode, path_text};
use gf_runtime::{Builder, Context, NativeWindow, Result, WeakContext, WindowId};
use std::cell::RefCell;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver as News, Sender};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};
use windows::Win32::Foundation::{HWND, LPARAM, POINT, POINTL};
use windows::Win32::Graphics::Gdi::ScreenToClient;
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance, IDataObject};
use windows::Win32::System::Ole::{
    DROPEFFECT, DROPEFFECT_COPY, DROPEFFECT_MOVE, DROPEFFECT_NONE, IDropTarget, IDropTarget_Impl,
    RegisterDragDrop, RevokeDragDrop,
};
use windows::Win32::System::SystemServices::{
    MK_CONTROL, MK_RBUTTON, MK_SHIFT, MODIFIERKEYS_FLAGS,
};
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, GetKeyState, VIRTUAL_KEY, VK_LBUTTON, VK_MENU, VK_RBUTTON,
};
use windows::Win32::UI::Shell::{
    CFSTR_DROPDESCRIPTION, CFSTR_LOGICALPERFORMEDDROPEFFECT, CFSTR_PERFORMEDDROPEFFECT,
    CFSTR_SHELLIDLIST, CLSID_DragDropHelper, DROPIMAGE_COPY, DROPIMAGE_INVALID, DROPIMAGE_LINK,
    DROPIMAGE_MOVE, DROPIMAGE_NONE, DROPIMAGETYPE, DSH_ALLOWDROPDESCRIPTIONTEXT,
    IDragSourceHelper2, IDropTargetHelper, SHDoDragDrop,
};
use windows::Win32::UI::WindowsAndMessaging::{
    DispatchMessageW, EnumChildWindows, GetWindowThreadProcessId, MSG, MWMO_INPUTAVAILABLE,
    MsgWaitForMultipleObjectsEx, PM_REMOVE, PeekMessageW, PostQuitMessage, QS_ALLINPUT,
    TranslateMessage, WM_QUIT,
};
use windows::core::{BOOL, Ref, implement};

/// The interface hears of a movement at most this often, about once for each picture.
const MOVE_EVERY: Duration = Duration::from_millis(8);

/// Lets windows accept what is dragged over them.
#[derive(Clone)]
pub struct Drops(Arc<Shared>);

/// `DropTarget`, which cannot be compared.
#[derive(Clone, PartialEq)]
struct Answer {
    effect: Option<TransferEffect>,
    name: Option<String>,
}

struct Shared {
    /// What the interface said last about the place below the pointer.
    answers: Mutex<HashMap<WindowId, Answer>>,
    /// Paths of the drag that began here. No other one can be over our windows meanwhile, and
    /// asking its data would keep the thread of the window busy that it began in.
    own: Mutex<Option<Arc<Vec<String>>>>,
    receiver: Arc<Receiver>,
    language: Arc<Language>,
}

pub fn register(drops: &Drops, builder: &mut Builder) {
    let shared = drops.0.clone();
    // In order: an answer about an earlier place must not replace that about the current one.
    builder.ordered::<SetDropTarget>(
        "shell.setDropTarget",
        |_| 0,
        move |context, DropTarget { effect, name }| {
            let answer = Answer { effect, name };
            shared.answers().insert(context.window(), answer);
            if context.window_closed() {
                shared.answers().remove(&context.window());
            }
            Ok(Empty {})
        },
    );
    let shared = drops.0.clone();
    builder.command::<BeginItemDrag>(move |context, params: BeginDrag| {
        let paths = items::paths(context, &params.items)?;
        // Before the drag, because this reads the disk. Without the button there is none.
        let found = sta::run(move || {
            let places = Places::find(&paths, is_pressed)?;
            Ok((places, paths.iter().map(path_text).collect()))
        });
        let (places, paths) = match found {
            Err(error) if error.code == ErrorCode::Cancelled => {
                return Ok(DragEnded { effect: None });
            }
            found => found?,
        };
        let allowed = data::effects_of(&params.allowed);
        let own = Own::new(&shared, paths);
        let effect = context.on_window_thread(move |_| {
            let _own = own;
            drag(&places, allowed)
        })??;
        Ok(DragEnded { effect })
    });
}

/// Paths of the drag that is running, for as long as this lives.
struct Own(Arc<Shared>);

impl Own {
    fn new(shared: &Arc<Shared>, paths: Vec<String>) -> Self {
        *shared.own() = Some(Arc::new(paths));
        Self(shared.clone())
    }
}

impl Drop for Own {
    fn drop(&mut self) {
        let before = self.0.own().take();
        drop(before);
    }
}

impl Shared {
    fn answers(&self) -> MutexGuard<'_, HashMap<WindowId, Answer>> {
        self.answers.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn own(&self) -> MutexGuard<'_, Option<Arc<Vec<String>>>> {
        self.own.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

fn is_pressed() -> bool {
    // SAFETY: a plain call.
    let pressed = |key: VIRTUAL_KEY| unsafe { GetAsyncKeyState(key.0.into()) } < 0;
    pressed(VK_LBUTTON) || pressed(VK_RBUTTON)
}

/// Runs until the button is released. Windows continues to deliver messages in the meantime.
fn drag(places: &Places, allowed: DROPEFFECT) -> Result<Option<TransferEffect>> {
    // The button may have been released while the items were looked up; Windows would then drop
    // them at once.
    if !is_pressed() || allowed == DROPEFFECT_NONE {
        return Ok(None);
    }
    let data = places.data_object()?;
    // SAFETY: plain calls on objects of this thread. Without a source of our own, the shell
    // uses the one of File Explorer, with its picture, its pointers and both buttons.
    let effect = unsafe {
        let helper: windows::core::Result<IDragSourceHelper2> =
            CoCreateInstance(&CLSID_DragDropHelper, None, CLSCTX_INPROC_SERVER);
        if let Ok(helper) = helper {
            // Lets targets write beside the pointer, such as "Copy to Documents".
            let _ = helper.SetFlags(DSH_ALLOWDROPDESCRIPTIONTEXT.0 as u32);
            let _ = helper.InitializeFromWindow(None, None, &data);
        }
        SHDoDragDrop(None, &data, None, allowed)
    }
    .map_err(|cause| items::error(&cause))?;
    Ok(done(&data, effect))
}

/// What the target did. A target that moves files itself, as all do that take paths, answers
/// with something else than a move, so that nobody deletes them again; the truth is in the data
/// object. GoodFiles never deletes anything after a drag, whatever the target says.
fn done(data: &IDataObject, effect: DROPEFFECT) -> Option<TransferEffect> {
    let said = data::number(data, data::format(CFSTR_LOGICALPERFORMEDDROPEFFECT));
    let all = |effect| data::effects_in(effect).into_iter().next();
    said.and_then(|said| all(DROPEFFECT(said)))
        .or_else(|| all(effect))
}

thread_local! {
    /// By window of the application: what accepts drops for it, and the windows inside it that
    /// have been registered.
    static TARGETS: RefCell<HashMap<isize, (IDropTarget, Vec<isize>)>> = RefCell::default();
}

impl Drops {
    pub(crate) fn new(receiver: Arc<Receiver>, language: Arc<Language>) -> Self {
        Self(Arc::new(Shared {
            answers: Mutex::default(),
            own: Mutex::default(),
            receiver,
            language,
        }))
    }

    pub(crate) fn window_closed(&self, window: WindowId) {
        self.0.answers().remove(&window);
    }

    /// Makes a window accept drops. `context` is that of the window. Call on its thread, when
    /// the page has loaded and again whenever a page has loaded: WebView2 has windows of its own
    /// inside, which would keep every drag for themselves, and creates new ones at times. Nobody
    /// can see whose registration a window has, so all are made anew.
    ///
    /// Fails when Windows refuses one of these windows, over which nothing can be dropped then.
    /// The others work, and the next call tries again. Keep the error where problems are noted.
    pub fn accept(&self, context: &Context, window: NativeWindow) -> Result<()> {
        let target = TARGETS
            .with_borrow_mut(|targets| targets.remove(&window))
            .map_or_else(
                || Target::new(self.0.clone(), context, hwnd(window)).into(),
                |(target, _)| target,
            );
        let mut all = vec![window];
        // SAFETY: plain calls; the callback gets the list, which outlives the call.
        unsafe {
            let list = LPARAM((&raw mut all) as isize);
            let _ = EnumChildWindows(Some(hwnd(window)), Some(add_window), list);
        }
        let result = keep_registered(&mut all, |inner| {
            // SAFETY: plain calls. The first fails when nothing is registered. Windows may refuse
            // the windows of other processes, so `AllowExternalDrop` must be off as well.
            unsafe {
                let _ = RevokeDragDrop(inner);
                RegisterDragDrop(inner, &target)
            }
        });
        TARGETS.with_borrow_mut(|targets| targets.insert(window, (target, all)));
        result
    }

    /// Call on the thread of the window before it is destroyed.
    pub fn refuse(window: NativeWindow) {
        let found = TARGETS.with_borrow_mut(|targets| targets.remove(&window));
        for inner in found.into_iter().flat_map(|(_, known)| known) {
            // SAFETY: a plain call. Fails when the window is gone.
            let _ = unsafe { RevokeDragDrop(hwnd(inner)) };
        }
    }
}

/// Leaves the windows for which `register` works. Answers with the first error about one of this
/// process that still exists.
fn keep_registered(
    windows: &mut Vec<isize>,
    register: impl Fn(HWND) -> windows::core::Result<()>,
) -> Result<()> {
    let mut result = Ok(());
    windows.retain(|&window| match register(hwnd(window)) {
        Ok(()) => true,
        Err(cause) => {
            if result.is_ok() && is_ours(window) {
                result = Err(items::error(&cause));
            }
            false
        }
    });
    result
}

fn hwnd(window: isize) -> HWND {
    HWND(window as *mut _)
}

/// Whether a window that still exists belongs to this process.
fn is_ours(window: isize) -> bool {
    let mut process = 0;
    // SAFETY: `process` lives until the call returns. Without the window it stays zero.
    unsafe { GetWindowThreadProcessId(hwnd(window), Some(&mut process)) };
    process == std::process::id()
}

unsafe extern "system" fn add_window(window: HWND, list: LPARAM) -> BOOL {
    // SAFETY: `accept` passes its list, which nobody else uses in the meantime.
    unsafe { &mut *(list.0 as *mut Vec<isize>) }.push(window.0 as isize);
    true.into()
}

/// A drag that is over the window now.
struct Over {
    data: IDataObject,
    allowed: DROPEFFECT,
    right_button: bool,
    news: Sender<DragOver>,
    heard: Arc<Mutex<Heard>>,
    /// Position and keys that the interface knows, and since when.
    told: Option<((i32, i32, u32, bool), Instant)>,
    /// What is written beside the pointer.
    described: Option<Answer>,
}

/// What the interface knows of a drag. It hears of one when its contents are known, which can
/// take a while.
#[derive(Clone, Copy, PartialEq)]
enum Heard {
    Nothing,
    /// The drag was gone before that.
    Never,
    Of {
        without_paths: bool,
    },
}

/// Where a drag has its paths.
enum Source {
    Own(Arc<Vec<String>>),
    Other(Passed<IDataObject>),
}

#[derive(Default)]
struct Carried {
    paths: Arc<Vec<String>>,
    without_paths: bool,
}

impl Source {
    /// Waits for the application where the drag began.
    fn read(self) -> Carried {
        match self {
            Self::Own(paths) if few_enough(&paths) => Carried {
                paths,
                without_paths: false,
            },
            Self::Own(_) => Carried::default(),
            Self::Other(data) => {
                let carried = Apartment::enter().and_then(|_apartment| {
                    let data = data.take().map_err(|cause| items::error(&cause))?;
                    let paths = data::paths(&data).unwrap_or_default();
                    // With nothing to drop, the interface accepts nothing.
                    if !few_enough(&paths) {
                        return Ok(Carried::default());
                    }
                    // Fetched like contents without a path, which is what they are later.
                    let without_paths = if paths.is_empty() {
                        data::content(&data).is_some()
                    } else {
                        is_passing(&data, &paths)
                    };
                    let paths = if without_paths { Vec::new() } else { paths };
                    Ok(Carried {
                        paths: Arc::new(paths),
                        without_paths,
                    })
                });
                carried.unwrap_or_default()
            }
        }
    }
}

/// Whether the source may delete the files as soon as the drop returns. Programs for archives
/// unpack into the temporary folder and delete that afterwards; they count on a target that
/// copies within the drop, and tell nobody. A file manager that shows this folder hands out the
/// items of the shell as well.
fn is_passing(data: &IDataObject, paths: &[String]) -> bool {
    if data::has(data, data::format(CFSTR_SHELLIDLIST)) {
        return false;
    }
    let folder = std::env::temp_dir();
    // Applications know it under a short name or under the long one.
    let long = folder.canonicalize().map(|folder| native::plain(&folder));
    let folders = [Some(folder), long.ok()];
    let folders: Vec<_> = folders.iter().flatten().map(inside).collect();
    let is_inside = |path: &String| {
        let path = path.to_lowercase();
        folders.iter().any(|folder| path.starts_with(folder))
    };
    paths.iter().any(is_inside)
}

/// What the paths of everything in a folder begin with.
fn inside(folder: &PathBuf) -> String {
    let folder = path_text(folder).to_lowercase();
    format!("{}\\", folder.trim_end_matches('\\'))
}

/// Tells the interface about one drag, from beginning to end, on a thread of its own: reading
/// the paths waits for another application, and messages with many of them take time to write.
fn speak(
    source: Source,
    news: &News<DragOver>,
    heard: &Mutex<Heard>,
    target: (&Shared, &Mutex<()>, &WeakContext),
) {
    let (shared, turn, context) = target;
    let carried = source.read();
    let Some(window) = context.upgrade().map(|context| context.window()) else {
        return;
    };
    // The drag before has left the window, but its last message may still be on the way.
    let _turn = turn.lock().unwrap_or_else(PoisonError::into_inner);
    {
        let mut heard = heard.lock().unwrap_or_else(PoisonError::into_inner);
        if *heard == Heard::Never {
            return;
        }
        // The answer to the last drag says nothing about this one.
        shared.answers().remove(&window);
        *heard = Heard::Of {
            without_paths: carried.without_paths,
        };
    }
    let mut next = None;
    while let Some(mut event) = next.take().or_else(|| news.recv().ok()) {
        while event.phase == DragPhase::Over {
            match news.try_recv() {
                Ok(later) if later.phase == DragPhase::Over => event = later,
                later => {
                    next = later.ok();
                    break;
                }
            }
        }
        if matches!(event.phase, DragPhase::Enter | DragPhase::Drop) {
            event.paths = carried.paths.to_vec();
        }
        event.without_paths = carried.without_paths;
        let Some(context) = context.upgrade() else {
            return;
        };
        let is_last = matches!(event.phase, DragPhase::Leave | DragPhase::Drop);
        context.emit_to_window(event);
        if is_last {
            return;
        }
    }
}

#[implement(IDropTarget)]
struct Target {
    window: HWND,
    id: WindowId,
    context: WeakContext,
    shared: Arc<Shared>,
    /// Draws the picture of the drag over other windows.
    helper: Option<IDropTargetHelper>,
    over: RefCell<Option<Over>>,
    /// Held while the interface hears of a drag.
    turn: Arc<Mutex<()>>,
}

impl Target {
    fn new(shared: Arc<Shared>, context: &Context, window: HWND) -> Self {
        // SAFETY: a plain call. Without the helper only the picture is missing.
        let helper = unsafe { CoCreateInstance(&CLSID_DragDropHelper, None, CLSCTX_INPROC_SERVER) };
        Self {
            window,
            id: context.window(),
            context: context.downgrade(),
            shared,
            helper: helper.ok(),
            over: RefCell::new(None),
            turn: Arc::default(),
        }
    }

    fn begin(&self, data: &IDataObject, allowed: DROPEFFECT, right_button: bool) {
        let own = self.shared.own().clone();
        let source = match own {
            Some(paths) => Some(Source::Own(paths)),
            None => Passed::new(data).ok().map(Source::Other),
        };
        let (news, events) = mpsc::channel();
        let heard = Arc::new(Mutex::new(Heard::Nothing));
        self.over.replace(Some(Over {
            data: data.clone(),
            allowed,
            right_button,
            news,
            heard: heard.clone(),
            told: None,
            described: None,
        }));
        // Without one, the interface hears nothing and the drop is refused.
        if let Some(source) = source {
            let (shared, turn) = (self.shared.clone(), self.turn.clone());
            let context = self.context.clone();
            std::thread::spawn(move || {
                speak(source, &events, &heard, (&shared, &turn, &context));
            });
        }
    }

    fn heard(&self) -> Heard {
        let over = self.over.borrow();
        over.as_ref().map_or(Heard::Never, |over| {
            *over.heard.lock().unwrap_or_else(PoisonError::into_inner)
        })
    }

    fn tell(&self, phase: DragPhase, keys: MODIFIERKEYS_FLAGS, at: &POINTL, alt: bool) {
        let over = self.over.borrow();
        let Some(over) = &*over else { return };
        let mut point = POINT { x: at.x, y: at.y };
        // SAFETY: plain calls on a live window; `point` lives until they return.
        let scale = unsafe {
            let _ = ScreenToClient(self.window, &mut point);
            f64::from(GetDpiForWindow(self.window).max(1)) / 96.0
        };
        let _ = over.news.send(DragOver {
            phase,
            x: f64::from(point.x) / scale,
            y: f64::from(point.y) / scale,
            // `speak` knows them.
            paths: Vec::new(),
            without_paths: false,
            allowed: data::effects_in(over.allowed),
            right_button: over.right_button,
            ctrl: keys.contains(MK_CONTROL),
            shift: keys.contains(MK_SHIFT),
            alt,
        });
    }

    /// What the interface has said, limited to what the source permits. Nothing until it says
    /// something.
    fn effect(&self) -> DROPEFFECT {
        if !matches!(self.heard(), Heard::Of { .. }) {
            return DROPEFFECT_NONE;
        }
        let answers = self.shared.answers();
        let wanted = answers.get(&self.id).and_then(|answer| answer.effect);
        let over = self.over.borrow();
        match (wanted, &*over) {
            (Some(wanted), Some(over)) => data::effect_of(wanted) & over.allowed,
            _ => DROPEFFECT_NONE,
        }
    }

    /// Writes beside the pointer what would happen.
    fn describe(&self) {
        if !matches!(self.heard(), Heard::Of { .. }) {
            return;
        }
        let Some(answer) = self.shared.answers().get(&self.id).cloned() else {
            return;
        };
        let data = match &mut *self.over.borrow_mut() {
            Some(over) if over.described.as_ref() != Some(&answer) => {
                over.described = Some(answer.clone());
                over.data.clone()
            }
            _ => return,
        };
        let (image, text) = sentence(&self.shared.language, &answer);
        let name = answer.name.as_deref().unwrap_or_default();
        // Nothing may be borrowed here: while the other application takes this, Windows can call
        // this target again. A source that does not take it shows the usual pointers.
        let _ = data::set(
            &data,
            data::format(CFSTR_DROPDESCRIPTION),
            &description(image, text, name),
        );
    }

    /// The text belongs to this window; the next one below the pointer may write none.
    fn undescribe(over: &Over) {
        if over.described.is_some() {
            let _ = data::set(
                &over.data,
                data::format(CFSTR_DROPDESCRIPTION),
                &description(DROPIMAGE_INVALID, "", ""),
            );
        }
    }

    fn leave(&self) {
        self.tell(
            DragPhase::Leave,
            MODIFIERKEYS_FLAGS(0),
            &POINTL::default(),
            false,
        );
        if let Some(over) = self.over.take() {
            let mut heard = over.heard.lock().unwrap_or_else(PoisonError::into_inner);
            if *heard == Heard::Nothing {
                *heard = Heard::Never;
            }
            drop(heard);
            Self::undescribe(&over);
        }
    }
}

fn sentence(language: &Language, target: &Answer) -> (DROPIMAGETYPE, &'static str) {
    let named = target.name.is_some();
    match target.effect {
        None => (DROPIMAGE_NONE, ""),
        Some(TransferEffect::Copy) if named => {
            (DROPIMAGE_COPY, language.choose("复制到 %1", "Copy to %1"))
        }
        Some(TransferEffect::Copy) => (DROPIMAGE_COPY, language.choose("复制", "Copy")),
        Some(TransferEffect::Move) if named => {
            (DROPIMAGE_MOVE, language.choose("移动到 %1", "Move to %1"))
        }
        Some(TransferEffect::Move) => (DROPIMAGE_MOVE, language.choose("移动", "Move")),
        Some(TransferEffect::Link) if named => (
            DROPIMAGE_LINK,
            language.choose("在 %1 中创建快捷方式", "Create shortcut in %1"),
        ),
        Some(TransferEffect::Link) => (
            DROPIMAGE_LINK,
            language.choose("创建快捷方式", "Create shortcut"),
        ),
    }
}

/// `DROPDESCRIPTION`: the picture, the sentence and what its `%1` stands for.
fn description(image: DROPIMAGETYPE, text: &str, name: &str) -> Vec<u8> {
    let mut bytes = image.0.to_le_bytes().to_vec();
    for text in [text, name] {
        let mut units = [0; 260];
        // The last one stays 0.
        for (unit, place) in text.encode_utf16().zip(&mut units[..259]) {
            *place = unit;
        }
        bytes.extend(units.into_iter().flat_map(u16::to_le_bytes));
    }
    bytes
}

fn point(at: &POINTL) -> POINT {
    POINT { x: at.x, y: at.y }
}

fn alt() -> bool {
    // SAFETY: a plain call.
    unsafe { GetKeyState(VK_MENU.0.into()) < 0 }
}

impl IDropTarget_Impl for Target_Impl {
    fn DragEnter(
        &self,
        data: Ref<IDataObject>,
        keys: MODIFIERKEYS_FLAGS,
        at: &POINTL,
        effect: *mut DROPEFFECT,
    ) -> windows::core::Result<()> {
        let data = data.ok()?;
        // SAFETY: the caller passes what the source permits, to be replaced by the answer.
        let allowed = unsafe { std::ptr::replace(effect, DROPEFFECT_NONE) };
        self.begin(data, allowed, keys.contains(MK_RBUTTON));
        self.tell(DragPhase::Enter, keys, at, alt());
        if let Some(helper) = &self.helper {
            // The page draws the items and what would happen while the pointer is over this
            // window, so the picture of Windows must not be seen as well.
            // SAFETY: plain calls on a live window.
            unsafe {
                let _ = helper.DragEnter(self.window, data, &point(at), DROPEFFECT_NONE);
                let _ = helper.Show(false);
            }
        }
        Ok(())
    }

    fn DragOver(
        &self,
        keys: MODIFIERKEYS_FLAGS,
        at: &POINTL,
        effect: *mut DROPEFFECT,
    ) -> windows::core::Result<()> {
        // Windows calls this for every movement and again and again without one, so what is
        // passed over here comes with a later call.
        let now = (at.x, at.y, keys.0, alt());
        let news = match &mut *self.over.borrow_mut() {
            Some(over) => match over.told {
                Some((told, _)) if told == now => false,
                Some((_, when)) if when.elapsed() < MOVE_EVERY => false,
                _ => {
                    over.told = Some((now, Instant::now()));
                    true
                }
            },
            None => false,
        };
        if news {
            self.tell(DragPhase::Over, keys, at, now.3);
        }
        self.describe();
        let answer = self.effect();
        // SAFETY: the caller passes a live value; the other is a plain call.
        unsafe {
            *effect = answer;
            if let Some(helper) = &self.helper {
                let _ = helper.DragOver(&point(at), answer);
            }
        }
        Ok(())
    }

    fn DragLeave(&self) -> windows::core::Result<()> {
        self.leave();
        if let Some(helper) = &self.helper {
            // SAFETY: plain calls. The next window shows the picture again.
            unsafe {
                let _ = helper.Show(true);
                let _ = helper.DragLeave();
            }
        }
        Ok(())
    }

    fn Drop(
        &self,
        data: Ref<IDataObject>,
        keys: MODIFIERKEYS_FLAGS,
        at: &POINTL,
        effect: *mut DROPEFFECT,
    ) -> windows::core::Result<()> {
        let data = data.ok()?;
        let mut accepted = self.effect();
        let without_paths = self.heard()
            == Heard::Of {
                without_paths: true,
            };
        // Before the interface hears of the drop, because it asks for these files then.
        let fetch = (without_paths && accepted != DROPEFFECT_NONE).then(|| {
            let receiver = &self.shared.receiver;
            receiver.fetch_drop(self.id, data, DROPEFFECT_COPY)
        });
        let fetch = fetch.transpose().unwrap_or_else(|_| {
            // The interface would wait for files that never come.
            accepted = DROPEFFECT_NONE;
            None
        });
        if let Some(helper) = &self.helper {
            // SAFETY: a plain call.
            let _ = unsafe { helper.Drop(data, &point(at), accepted) };
        }
        if accepted == DROPEFFECT_NONE {
            self.leave();
            // SAFETY: the caller passes a live value.
            unsafe { *effect = DROPEFFECT_NONE };
            return Ok(());
        }
        self.tell(DragPhase::Drop, keys, at, alt());
        if let Some(over) = self.over.take() {
            Target::undescribe(&over);
        }
        let done = if without_paths {
            // Fetching is always a copy.
            DROPEFFECT_COPY
        } else if accepted == DROPEFFECT_MOVE {
            // `ops` moves the files, so the source must not delete them. For that it has to
            // hear of something else than a move.
            let set = |name, effect| data::set_effect(data, name, effect);
            let _ = set(CFSTR_PERFORMEDDROPEFFECT, DROPEFFECT_NONE);
            let _ = set(CFSTR_LOGICALPERFORMEDDROPEFFECT, DROPEFFECT_MOVE);
            DROPEFFECT_NONE
        } else {
            accepted
        };
        // SAFETY: as above.
        unsafe { *effect = done };
        if let Some(fetch) = fetch.filter(|fetch| fetch.must_wait) {
            wait(&fetch);
        }
        Ok(())
    }
}

/// Keeps the window alive while the source gives out its data, which it does only until the
/// drop returns. Ends when everything is there, or when the person stops it.
fn wait(fetch: &Fetch) {
    let mut message = MSG::default();
    while !fetch.finished() {
        // SAFETY: plain calls; `message` outlives them.
        unsafe {
            MsgWaitForMultipleObjectsEx(None, 15, QS_ALLINPUT, MWMO_INPUTAVAILABLE);
            while PeekMessageW(&mut message, None, 0, 0, PM_REMOVE).as_bool() {
                if message.message == WM_QUIT {
                    // Meant for the main loop.
                    PostQuitMessage(message.wParam.0 as i32);
                    fetch.stop();
                    return;
                }
                let _ = TranslateMessage(&message);
                DispatchMessageW(&message);
            }
        }
    }
}

#[cfg(test)]
mod tests;
