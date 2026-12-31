//! The window: connects the model, the picture, the controls and the work with Windows.
//!
//! Everything runs on one thread, except the work and what reads files or paints the folder. State is borrowed only for short whiles and
//! never during a call that can send a message, because Windows may answer it by calling this
//! module again.

use super::arguments::Arguments;
use super::canvas::Canvas;
use super::controls::{Control, PARTS, Part, is_check_box};
use super::environment;
use super::folder::{Folder, Layers};
use super::layout::{HEIGHT, Layout, TITLE_BAR, Tip, WIDTH};
use super::mailbox::{Mailbox, WM_NEWS};
use super::messages::{Language, Messages};
use super::model::{Action, Model, Screen};
use super::pixels::direct2d;
use super::reached;
use super::scene::{Around, Scene, Spot, close_button, minimize_button};
use super::state::{Hint, State};
use super::surface::Surface;
use super::text::Fonts;
use super::theme::Theme;
use super::work::{Choice, Problem, Progress, Work};
use gf_setup::system::{build, choose_folder};
use std::cell::{Cell, RefCell};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};
use windows::Win32::Foundation::{
    COLORREF, HINSTANCE, HWND, LPARAM, LRESULT, POINT, RECT, WAIT_TIMEOUT, WPARAM,
};
use windows::Win32::Graphics::Direct2D::ID2D1Factory;
use windows::Win32::Graphics::Dwm::{
    DWM_TIMING_INFO, DWMWA_BORDER_COLOR, DWMWA_CLOAK, DWMWA_USE_IMMERSIVE_DARK_MODE,
    DWMWINDOWATTRIBUTE, DwmGetCompositionTimingInfo, DwmSetWindowAttribute,
};
use windows::Win32::Graphics::Gdi::{
    BeginPaint, CreateSolidBrush, DeleteObject, EndPaint, FillRect, GetDC, GetMonitorInfoW, HDC,
    MONITOR_DEFAULTTONEAREST, MONITORINFO, MapWindowPoints, MonitorFromRect, MonitorFromWindow,
    PAINTSTRUCT, RDW_ALLCHILDREN, RDW_INVALIDATE, RDW_UPDATENOW, REDRAW_WINDOW_FLAGS, RedrawWindow,
    ReleaseDC, ScreenToClient,
};
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx,
    CoUninitialize,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Ole::{OleInitialize, OleUninitialize};
use windows::Win32::System::Performance::{QueryPerformanceCounter, QueryPerformanceFrequency};
use windows::Win32::System::Variant::VARIANT;
use windows::Win32::UI::Accessibility::{
    CAccPropServices, IAccPropServices, LiveSetting_Property_GUID, NotifyWinEvent, Polite,
};
use windows::Win32::UI::Controls::{
    ICC_PROGRESS_CLASS, ICC_STANDARD_CLASSES, INITCOMMONCONTROLSEX, InitCommonControlsEx,
    WM_MOUSELEAVE,
};
use windows::Win32::UI::HiDpi::{
    DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, GetDpiForWindow, GetSystemMetricsForDpi,
    SetProcessDpiAwarenessContext,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetActiveWindow, GetDoubleClickTime, GetFocus, GetKeyState, SetFocus, TME_LEAVE, TME_NONCLIENT,
    TRACKMOUSEEVENT, TrackMouseEvent, VK_ESCAPE, VK_MENU, VK_RETURN, VK_SHIFT, VK_TAB,
};
use windows::Win32::UI::Shell::ShellExecuteW;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{BOOL, HSTRING, Result, w};

const LICENSE: &str = concat!(env!("CARGO_PKG_REPOSITORY"), "/blob/main/LICENSE");

/// The number of a control in `PARTS` was pressed.
const WM_ACT: u32 = WM_APP;

/// Moves the picture while Windows runs a message loop of its own, such as when the window is
/// dragged.
const FRAME_TIMER: usize = 1;
const FRAME: Duration = Duration::from_millis(8);

#[cfg(any(debug_assertions, feature = "simulate"))]
type Advance = Box<dyn Fn(&mut Model)>;

/// The pointer has stayed where something explains itself.
const TIP_TIMER: usize = 2;
#[cfg(any(debug_assertions, feature = "simulate"))]
const MEASURE_TIMER: usize = 3;
const TIP_DELAY: u32 = 500;

/// How long the window waits for its first page before it appears without it. Mostly the page
/// is there by then, and nothing has to change on the open window.
const GRACE: Duration = Duration::from_millis(50);

/// When the program has taken longer than this to get to its window, Windows still reads most of
/// what it needs from the disk, and the first page will take several times as long. Otherwise
/// this takes a tenth of it.
const SLOW_START: Duration = Duration::from_millis(250);

/// Leaves a little of the desktop around a window that hardly fits.
const ROOM: f32 = 0.96;

/// `E_UNEXPECTED`, for a failure of this program itself.
const UNEXPECTED: &str = "0x8000FFFF";

thread_local! {
    static WINDOW: RefCell<Option<Rc<Window>>> = const { RefCell::new(None) };
}

pub fn current() -> Option<Rc<Window>> {
    WINDOW.with(|cell| cell.borrow().clone())
}

/// Shows the window until it closes, and returns the exit code.
pub fn run(work: Arc<dyn Work>, arguments: &Arguments) -> Result<u8> {
    // SAFETY: plain calls that set up the process and this thread, in the required order.
    unsafe {
        // Fails only when a manifest already set it.
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        OleInitialize(None)?;
    }
    reached("com");
    let window = Window::open(work, arguments, environment::running_for() > SLOW_START)?;
    window.show();
    window.run();
    let code = window.exit_code();
    WINDOW.with(|cell| cell.take());
    drop(window);
    // SAFETY: nothing of COM is left on this thread.
    unsafe { OleUninitialize() };
    Ok(code)
}

pub struct Window {
    handle: HWND,
    direct2d: ID2D1Factory,
    fonts: Fonts,
    folder: RefCell<Folder>,
    work: Arc<dyn Work>,
    mailbox: Mailbox,
    controls: RefCell<Vec<Control>>,
    /// Marks the texts that screen readers should read out when they change.
    announcer: Option<IAccPropServices>,
    state: RefCell<State>,
    surface: RefCell<Option<Surface>>,
    /// The picture is older than the state.
    stale: Cell<bool>,
    /// The control that has the focus while the window is active.
    focus: Cell<HWND>,
    /// The work has ended, and the bar still has to arrive at its end.
    ending: RefCell<Option<std::result::Result<(), Problem>>>,
    /// When and where the person has clicked last.
    clicked: Cell<(f64, POINT)>,
    /// A dialog is open, or the application is starting.
    waiting: Cell<bool>,
    born: Instant,
    /// Set for tests and pictures, otherwise as Windows says.
    fixed_theme: Option<Theme>,
    fixed_scale: Option<f32>,
    /// Brings the model to the state that a simulation is about.
    #[cfg(any(debug_assertions, feature = "simulate"))]
    advance: Option<Advance>,
    #[cfg(any(debug_assertions, feature = "simulate"))]
    measure: RefCell<Option<super::measure::Measure>>,
}

impl Window {
    /// Creates the window, still hidden unless the start is `slow`: then it appears at once,
    /// empty. The thread must have initialised COM.
    fn open(work: Arc<dyn Work>, arguments: &Arguments, slow: bool) -> Result<Rc<Self>> {
        let language = match &arguments.language {
            Some(name) => Language::named(name),
            None => environment::language(),
        };
        let mut model = Model::new(Messages::new(language));
        model.desktop_shortcut = !arguments.no_desktop_shortcut;
        model.delete_data = arguments.delete_data;
        #[cfg(any(debug_assertions, feature = "simulate"))]
        let (fixed_theme, fixed_scale) = (
            arguments
                .test
                .theme
                .as_deref()
                .and_then(super::render::named_theme),
            arguments.test.scale,
        );
        #[cfg(not(any(debug_assertions, feature = "simulate")))]
        let (fixed_theme, fixed_scale) = (None, None);

        let title = model.messages.text(if work.uninstalls() {
            "window.uninstall"
        } else {
            "window.install"
        });
        let (instance, handle) = create(title)?;
        reached("window");
        let mailbox = Mailbox::new(handle);
        // Both go on while this thread prepares the rest.
        {
            let (work, mailbox) = (work.clone(), mailbox.clone());
            let wanted = arguments.folder.clone();
            std::thread::spawn(move || {
                let start = catch_unwind(AssertUnwindSafe(|| work.start()));
                let start = start.unwrap_or_else(|_| Err(unexpected()));
                reached("state");
                let folder = wanted.map(|folder| work.folder_in(&folder));
                mailbox.put(|inbox| {
                    inbox.started = Some(start);
                    inbox.folder = folder;
                });
            });
        }
        let theme = fixed_theme.unwrap_or_else(environment::theme);
        let mut folder = Folder::default();
        let (scale, area) = scale_of(handle, None, fixed_scale);
        paint(&mut folder, &mailbox, scale, theme);
        if slow {
            decorate(handle, &theme);
            place(handle, None, scale, area);
            show_empty(handle, &theme);
            reached("background");
        }

        reached("theme");
        let fonts = Fonts::new(language)?;
        reached("fonts");
        let view = model.view();
        let layout = Layout::new(&view, &fonts)?;
        let state = State::new(model, view, layout, Some(theme));
        reached("layout");
        let direct2d = direct2d()?;
        reached("direct2d");
        let window = Rc::new(Self {
            handle,
            folder: RefCell::new(folder),
            direct2d,
            fonts,
            work,
            mailbox,
            controls: RefCell::default(),
            // SAFETY: a plain call.
            announcer: unsafe { CoCreateInstance(&CAccPropServices, None, CLSCTX_INPROC_SERVER) }
                .ok(),
            state: RefCell::new(state),
            surface: RefCell::new(None),
            stale: Cell::new(true),
            focus: Cell::new(handle),
            ending: RefCell::new(None),
            clicked: Cell::new((f64::NEG_INFINITY, POINT::default())),
            waiting: Cell::new(false),
            born: Instant::now(),
            fixed_theme,
            fixed_scale,
            #[cfg(any(debug_assertions, feature = "simulate"))]
            advance: arguments.test.simulate.clone().and_then(|name| {
                let simulation = super::simulate::Simulation::named(&name)?;
                Some(Box::new(move |model: &mut Model| simulation.advance(&name, model)) as _)
            }),
            #[cfg(any(debug_assertions, feature = "simulate"))]
            measure: RefCell::new(
                arguments
                    .test
                    .measure
                    .clone()
                    .map(super::measure::Measure::new),
            ),
        });
        WINDOW.with(|cell| cell.replace(Some(window.clone())));
        let controls = (0..PARTS.len())
            .map(|index| Control::new(handle, instance, index))
            .collect::<Result<Vec<_>>>()?;
        window.announce(&controls);
        *window.controls.borrow_mut() = controls;
        reached("controls");
        super::icon::set(handle, instance);
        window.apply_theme();
        window.place(None);
        window.show_controls();
        window.focus_first();
        #[cfg(any(debug_assertions, feature = "simulate"))]
        if let Some(name) = &arguments.test.simulate
            && name.ends_with("-focus")
        {
            // As after the first keys, like in the pictures of `--render`.
            window.use_keyboard(true, true);
        }
        Ok(window)
    }

    fn show(&self) {
        reached("window complete");
        self.wait_for_page();
        reached("page");
        // SAFETY: plain calls on the window of this thread.
        unsafe {
            if IsWindowVisible(self.handle).as_bool() {
                self.draw_now();
                reached("picture");
            } else {
                // It appears together with its picture, not empty.
                attribute(self.handle, DWMWA_CLOAK, &BOOL(1));
                let _ = ShowWindow(self.handle, SW_SHOWNORMAL);
                reached("shown");
                self.draw_now();
                reached("picture");
                attribute(self.handle, DWMWA_CLOAK, &BOOL(0));
                let _ = SetForegroundWindow(self.handle);
            }
        }
        self.measured();
    }

    /// Both what is on the first page and its folder are there.
    fn is_complete(&self) -> bool {
        let is_known = self.state.borrow().model.screen != Screen::Loading;
        is_known && self.folder.borrow().is_ready()
    }

    /// See [`GRACE`].
    fn wait_for_page(&self) {
        let since = Instant::now();
        while !self.is_complete() {
            let left = GRACE.saturating_sub(since.elapsed()).as_millis() as u32;
            let mut message = MSG::default();
            // SAFETY: plain calls; `message` lives until its call returns.
            unsafe {
                if left == 0
                    || MsgWaitForMultipleObjects(None, false, left, QS_POSTMESSAGE) == WAIT_TIMEOUT
                {
                    break;
                }
                let window = Some(self.handle);
                while PeekMessageW(&mut message, window, WM_NEWS, WM_NEWS, PM_REMOVE).as_bool() {}
            }
            self.news();
        }
        // Whatever is there is not on its way.
        self.state.borrow_mut().rest();
    }

    /// For `--measure`: the window has a new picture on the screen.
    fn measured(&self) {
        #[cfg(any(debug_assertions, feature = "simulate"))]
        if let Some(measure) = &mut *self.measure.borrow_mut() {
            measure.shown(self.is_complete());
            // SAFETY: a plain call on the window of this thread.
            unsafe { SetTimer(Some(self.handle), MEASURE_TIMER, 50, None) };
        }
    }

    /// For `--measure`: begins the work, and ends when the last page has been there for a while.
    #[cfg(any(debug_assertions, feature = "simulate"))]
    fn go_on(&self) {
        const REST: f64 = 700.0;
        let (rests, screen, scale) = {
            let state = self.state.borrow();
            let rests = !state.moves(self.now()) && self.now() - state.turned.max(0.0) > REST;
            (rests, state.model.screen.clone(), state.scale)
        };
        if self.measure.borrow().is_none() || !rests {
            return;
        }
        match screen {
            Screen::Ready if self.is_complete() => self.act(Action::Begin),
            Screen::Loading | Screen::Ready | Screen::Working { .. } => {}
            Screen::Done | Screen::Failed(_) | Screen::NotOpened { .. } => {
                if let Some(measure) = self.measure.take()
                    && let Err(error) = measure.write(self.handle, scale)
                {
                    eprintln!("{error}");
                }
                self.close();
            }
        }
    }

    fn run(&self) {
        let mut moved = false;
        while self.turn(&mut moved) {}
    }

    /// Handles what has come in, then draws the next picture or waits. Returns whether the
    /// window goes on.
    fn turn(&self, moved: &mut bool) -> bool {
        let start = Instant::now();
        let mut message = MSG::default();
        // SAFETY: the usual loop; `message` outlives every call.
        unsafe {
            while PeekMessageW(&mut message, None, 0, 0, PM_REMOVE).as_bool() {
                if message.message == WM_QUIT {
                    return false;
                }
                self.handle(&message);
                // Many messages must not keep the picture from moving.
                if start.elapsed() > FRAME {
                    break;
                }
            }
        }
        self.arrive();
        let moves = self.moves();
        if moves || *moved {
            // Once more after the last movement, for the picture at rest.
            self.frame();
        } else if start.elapsed() <= FRAME {
            #[cfg(any(debug_assertions, feature = "simulate"))]
            if let Some(measure) = &mut *self.measure.borrow_mut() {
                measure.pause();
            }
            // SAFETY: a plain call. Nothing happens until the next message.
            let _ = unsafe { WaitMessage() };
        }
        *moved = moves;
        true
    }

    /// Draws the picture, then waits until the screen can take another.
    fn frame(&self) {
        #[cfg(any(debug_assertions, feature = "simulate"))]
        let start = Instant::now();
        self.draw_now();
        #[cfg(any(debug_assertions, feature = "simulate"))]
        let drawn = self.now();
        std::thread::sleep(until_next_picture().unwrap_or(FRAME));
        #[cfg(any(debug_assertions, feature = "simulate"))]
        if let Some(measure) = &mut *self.measure.borrow_mut() {
            let start = (start - self.born).as_secs_f64() * 1000.0;
            measure.picture(self.state.borrow().turned, start, drawn, self.now());
            measure.shown(self.is_complete());
        }
    }

    fn handle(&self, message: &MSG) {
        if self.key(message) {
            return;
        }
        // SAFETY: `message` came from the queue of this thread.
        unsafe {
            let _ = TranslateMessage(message);
            DispatchMessageW(message);
        }
    }

    fn exit_code(&self) -> u8 {
        match &self.state.borrow().model.screen {
            Screen::Done | Screen::NotOpened { .. } => 0,
            Screen::Failed(problem) => problem.exit_code(),
            Screen::Loading | Screen::Ready | Screen::Working { .. } => {
                Problem::Canceled.exit_code()
            }
        }
    }

    fn now(&self) -> f64 {
        self.born.elapsed().as_secs_f64() * 1000.0
    }

    /// Whether the picture changes on its own. A hidden one does not.
    fn moves(&self) -> bool {
        // SAFETY: a plain call.
        let hidden = unsafe { IsIconic(self.handle).as_bool() };
        !hidden && self.state.borrow().moves(self.now())
    }

    pub fn redraw(&self) {
        self.stale.set(true);
        self.paint_soon(REDRAW_WINDOW_FLAGS(0));
    }

    fn draw_now(&self) {
        self.stale.set(true);
        self.paint_soon(RDW_UPDATENOW);
    }

    fn paint_soon(&self, flags: REDRAW_WINDOW_FLAGS) {
        // SAFETY: a plain call on the window of this thread.
        unsafe {
            let _ = RedrawWindow(
                Some(self.handle),
                None,
                None,
                RDW_INVALIDATE | RDW_ALLCHILDREN | flags,
            );
        }
    }

    /// Copies the part of the picture where `control` is, or all of it for the window.
    pub fn paint(&self, control: HWND, context: HDC) {
        let mut corner = [POINT::default()];
        let mut size = RECT::default();
        // SAFETY: plain calls; both structures live until they return.
        unsafe {
            if control != self.handle {
                MapWindowPoints(Some(control), Some(self.handle), &mut corner);
            }
            if GetClientRect(control, &mut size).is_err() {
                return;
            }
        }
        if self.stale.replace(false) {
            // Without a new picture the last one stays.
            let drawn = self.draw();
            debug_assert!(drawn.is_ok(), "{drawn:?}");
        }
        if let Some(surface) = &*self.surface.borrow() {
            surface.copy(context, corner[0].x, corner[0].y, size);
        }
    }

    fn draw(&self) -> Result<()> {
        let now = self.now();
        let focus = self.focused();
        let mut state = self.state.borrow_mut();
        #[cfg(test)]
        {
            state.drawn += 1;
        }
        state.hover.retain(|(_, visible)| visible.at(now) > 0.0);
        let state = &*state;
        let (width, height) = pixels(state.scale);
        let mut surface = self.surface.borrow_mut();
        let surface = match &mut *surface {
            Some(surface) if (surface.width, surface.height) == (width, height) => surface,
            surface => surface.insert(Surface::new(&self.direct2d, width, height)?),
        };
        reached("surface");
        surface.draw(state.scale, |target| {
            let scene = |view, layout, moment| Scene {
                view,
                layout,
                fonts: &self.fonts,
                theme: &state.theme,
                moment,
            };
            let leaving = state.leaving(now);
            let leaving = leaving
                .as_ref()
                .map(|(page, moment)| scene(&page.view, &page.layout, moment));
            let around = Around {
                leaving: leaving.as_ref(),
                tip: state.tip.as_ref().map(|(_, tip, _)| tip),
            };
            let moment = state.moment(now, focus);
            scene(&state.view, &state.layout, &moment).draw(
                Canvas::new(target, state.scale)?,
                &mut self.folder.borrow_mut(),
                &around,
            )
        })
    }

    fn focused(&self) -> Option<Action> {
        // SAFETY: plain calls; without a focus the number is 0.
        let number = unsafe { GetDlgCtrlID(GetFocus()) } as usize;
        match PARTS.get(number.wrapping_sub(1)) {
            Some(Part::Control(action)) => Some(*action),
            _ => None,
        }
    }

    pub fn press(&self, action: Action, pressed: bool) {
        self.state.borrow_mut().pressed = pressed.then_some(Spot::Control(action));
    }

    pub fn hover(&self, spot: Spot, over: bool) {
        if self.state.borrow_mut().hover(spot, over, self.now()) {
            self.redraw();
        }
    }

    /// Changes the model, then everything that shows it.
    fn change(&self, change: impl FnOnce(&mut Model)) {
        let now = self.now();
        let turned = {
            let mut state = self.state.borrow_mut();
            change(&mut state.model);
            let view = state.model.view();
            if view == state.view {
                return;
            }
            let Ok(layout) = Layout::new(&view, &self.fonts) else {
                return;
            };
            state.show(view, layout, now)
        };
        self.show_controls();
        if turned {
            self.focus_first();
        }
        self.redraw();
    }

    /// Puts every control where the picture has it.
    fn show_controls(&self) {
        let shown = self.state.borrow().shown();
        let mut changed = Vec::new();
        for (control, shown) in self.controls.borrow_mut().iter_mut().zip(shown) {
            if control.show(shown) && is_announced(control.part) {
                changed.push(control.handle);
            }
        }
        for control in changed {
            // SAFETY: a plain call.
            unsafe {
                NotifyWinEvent(
                    EVENT_OBJECT_LIVEREGIONCHANGED,
                    control,
                    OBJID_CLIENT.0,
                    CHILDID_SELF as i32,
                );
            }
        }
    }

    fn announce(&self, controls: &[Control]) {
        let Some(announcer) = &self.announcer else {
            return;
        };
        let name = {
            let state = self.state.borrow();
            HSTRING::from(state.model.messages.text("working.progress"))
        };
        let id = CHILDID_SELF;
        for control in controls {
            // SAFETY: plain calls on controls of this thread. Without this, screen readers
            // still find every control but do not speak by themselves.
            unsafe {
                if is_announced(control.part) {
                    let polite = VARIANT::from(Polite.0);
                    let _ = announcer.SetHwndProp(
                        control.handle,
                        OBJID_CLIENT.0 as u32,
                        id,
                        LiveSetting_Property_GUID,
                        &polite,
                    );
                } else if control.part == Part::Progress {
                    let _ = announcer.SetHwndPropStr(
                        control.handle,
                        OBJID_CLIENT.0 as u32,
                        id,
                        windows::Win32::UI::Accessibility::PROPID_ACC_NAME,
                        &name,
                    );
                }
            }
        }
    }

    fn focus_first(&self) {
        let first = self.state.borrow().view.first_focus();
        let control = first.and_then(|action| self.control(action));
        self.set_focus(control.unwrap_or(self.handle));
    }

    fn control(&self, action: Action) -> Option<HWND> {
        let index = PARTS
            .iter()
            .position(|part| *part == Part::Control(action))?;
        // SAFETY: a plain call.
        unsafe { GetDlgItem(Some(self.handle), index as i32 + 1) }.ok()
    }

    fn set_focus(&self, control: HWND) {
        self.focus.set(control);
        // SAFETY: plain calls. In a window behind others, `SetFocus` would bring it forward.
        unsafe {
            if GetActiveWindow() == self.handle {
                let _ = SetFocus(Some(control));
            }
        }
    }

    /// Handles the keys that work everywhere in the window.
    fn key(&self, message: &MSG) -> bool {
        const FIRST: u32 = 1 << 30;
        let repeated = message.lParam.0 as u32 & FIRST != 0;
        let key = message.wParam.0 as u16;
        match message.message {
            WM_LBUTTONDOWN | WM_LBUTTONDBLCLK | WM_RBUTTONDOWN | WM_NCLBUTTONDOWN => {
                self.use_keyboard(false, false);
                self.point_at(None);
                matches!(message.message, WM_LBUTTONDOWN | WM_LBUTTONDBLCLK)
                    && self.is_second_click(message.pt)
            }
            WM_SYSKEYDOWN if key == VK_MENU.0 => {
                self.use_keyboard(true, true);
                false
            }
            WM_SYSKEYDOWN if !repeated => {
                let found = {
                    let state = self.state.borrow();
                    let labels = state.view.labels();
                    let found = labels.iter().find(|(_, label)| {
                        label
                            .key
                            .is_some_and(|letter| u32::from(key) == u32::from(letter))
                    });
                    found.map(|(action, _)| *action)
                };
                if let Some(action) = found {
                    if let Some(control) = self.control(action) {
                        self.set_focus(control);
                    }
                    self.act(action);
                }
                found.is_some()
            }
            WM_KEYDOWN => {
                self.use_keyboard(true, false);
                if key == VK_TAB.0 {
                    self.next_control();
                } else if key == VK_RETURN.0 && !repeated {
                    self.enter();
                } else if key == VK_ESCAPE.0 && !repeated {
                    // SAFETY: a plain call.
                    unsafe { SendMessageW(self.handle, WM_CLOSE, None, None) };
                }
                key == VK_TAB.0 || key == VK_RETURN.0 || key == VK_ESCAPE.0
            }
            _ => false,
        }
    }

    /// The second half of a double click on the last page must not press the button that took
    /// the place of the first one. Any other click counts at once.
    fn is_second_click(&self, at: POINT) -> bool {
        let now = self.now();
        let (before, place) = self.clicked.replace((now, at));
        // SAFETY: plain calls.
        let (time, width, height) = unsafe {
            (
                f64::from(GetDoubleClickTime()),
                GetSystemMetrics(SM_CXDOUBLECLK),
                GetSystemMetrics(SM_CYDOUBLECLK),
            )
        };
        let near = (at.x - place.x).abs() <= width / 2 && (at.y - place.y).abs() <= height / 2;
        near && now - before < time && self.state.borrow().turned >= before
    }

    /// The pointer is where something explains itself, or not any more.
    fn point_at(&self, hint: Option<Hint>) {
        let mut state = self.state.borrow_mut();
        if state.pointed == hint && (hint.is_some() || state.tip.is_none()) {
            return;
        }
        state.pointed = hint;
        let shown = state.tip.take().is_some();
        drop(state);
        // SAFETY: plain calls on the window of this thread.
        unsafe {
            match hint {
                Some(_) => {
                    SetTimer(Some(self.handle), TIP_TIMER, TIP_DELAY, None);
                }
                None => {
                    let _ = KillTimer(Some(self.handle), TIP_TIMER);
                }
            }
        }
        if shown {
            self.redraw();
        }
    }

    fn explain(&self, hint: Option<Hint>) {
        let now = self.now();
        let mut state = self.state.borrow_mut();
        let tip = match hint {
            Some(Hint::Path) => state
                .layout
                .shortened
                .as_ref()
                .map(|(anchor, path)| Tip::new(*anchor, path, true, &self.fonts)),
            Some(Hint::Close) => {
                let text = state.model.messages.text("tooltip.closeLater");
                Some(Tip::new(close_button(), text, false, &self.fonts))
            }
            None => None,
        };
        let tip = tip.and_then(Result::ok);
        if tip.is_none() && state.tip.is_none() {
            return;
        }
        state.explain(hint.zip(tip), now);
        drop(state);
        self.redraw();
    }

    /// Which explanation belongs to a point of the client area.
    fn hint_at(&self, point: LPARAM) -> Option<Hint> {
        let state = self.state.borrow();
        let x = f32::from(point.0 as i16) / state.scale;
        let y = f32::from((point.0 >> 16) as i16) / state.scale;
        let (path, _) = state.layout.shortened.as_ref()?;
        let over = (path.x..path.right()).contains(&x) && (path.y..path.bottom()).contains(&y);
        over.then_some(Hint::Path)
    }

    fn use_keyboard(&self, used: bool, keys: bool) {
        let mut state = self.state.borrow_mut();
        let keys = state.keys || keys;
        if (state.keyboard, state.keys) != (used, keys) {
            (state.keyboard, state.keys) = (used, keys);
            drop(state);
            self.redraw();
        }
    }

    fn next_control(&self) {
        // SAFETY: plain calls on the window of this thread.
        unsafe {
            let back = GetKeyState(VK_SHIFT.0.into()) < 0;
            let from = (self.focus.get() != self.handle).then(|| self.focus.get());
            if let Ok(next) = GetNextDlgTabItem(self.handle, from, back)
                && IsWindowVisible(next).as_bool()
            {
                self.set_focus(next);
            }
        }
        // The path itself cannot have the focus; the button beside it changes it.
        let path = self.focused() == Some(Action::ChangeFolder);
        self.explain(path.then_some(Hint::Path));
    }

    /// Presses the button with the focus, otherwise the main one.
    fn enter(&self) {
        let action = match self.focused() {
            Some(action) if !is_check_box(action) => Some(action),
            _ => {
                let state = self.state.borrow();
                let main = state.view.main_button();
                main.filter(|_| !state.view.is_careful())
                    .map(|button| button.action)
            }
        };
        if let Some(action) = action {
            self.act(action);
        }
    }

    fn act(&self, action: Action) {
        // The page may have changed since the person pressed.
        let possible = {
            let state = self.state.borrow();
            let labels = state.view.labels();
            labels.iter().any(|(shown, _)| *shown == action)
        };
        if !possible || self.waiting.get() {
            return;
        }
        match action {
            Action::Begin => self.begin(),
            Action::ChangeFolder => {
                self.waiting.set(true);
                let (now, title) = {
                    let model = &self.state.borrow().model;
                    let title = model.messages.text("install.choose").to_owned();
                    (model.folder.clone(), title)
                };
                let chosen = choose_folder(self.handle, &title, &now);
                self.waiting.set(false);
                if let Ok(Some(chosen)) = chosen {
                    let (work, mailbox) = (self.work.clone(), self.mailbox.clone());
                    std::thread::spawn(move || {
                        let folder = work.folder_in(&chosen);
                        mailbox.put(|inbox| inbox.folder = Some(folder));
                    });
                }
            }
            Action::DesktopShortcut => {
                self.change(|model| model.desktop_shortcut = !model.desktop_shortcut);
            }
            Action::DeleteData => self.change(|model| model.delete_data = !model.delete_data),
            Action::Cancel => self.cancel(),
            Action::Close => self.close(),
            Action::Open => {
                self.waiting.set(true);
                let (work, mailbox) = (self.work.clone(), self.mailbox.clone());
                // SAFETY: a plain call. Without it, the application opens behind other windows.
                let _ = unsafe { AllowSetForegroundWindow(ASFW_ANY) };
                std::thread::spawn(move || {
                    let opened = work.open();
                    mailbox.put(|inbox| inbox.opened = Some(opened));
                });
            }
            Action::OpenFolder => {
                let folder = match &self.state.borrow().model.screen {
                    Screen::Failed(Problem::Data { folder } | Problem::Kept { folder }) => {
                        HSTRING::from(folder.as_path())
                    }
                    _ => return,
                };
                open(folder);
            }
            Action::CopyDetails => {
                let windows = build().map_or_else(|_| String::new(), |build| build.to_string());
                let details = self.state.borrow().model.details(&windows);
                if details.is_some_and(|text| super::clipboard::copy(self.handle, &text).is_ok()) {
                    self.change(|model| model.copied = true);
                }
            }
            Action::License => open(HSTRING::from(LICENSE)),
        }
    }

    fn begin(&self) {
        let mailbox = self.mailbox.clone();
        let reports = mailbox.clone();
        let progress = Arc::new(Progress::new(move |step, done| {
            reports.report(step, done);
        }));
        let (choice, uninstalls, delete_data) = {
            let mut state = self.state.borrow_mut();
            state.running = Some(progress.clone());
            state.closing = false;
            let model = &state.model;
            let choice = Choice {
                folder: model.folder.clone(),
                desktop_shortcut: model.desktop_shortcut,
            };
            (choice, model.uninstalls(), model.delete_data)
        };
        self.change(Model::begin);
        let work = self.work.clone();
        std::thread::spawn(move || {
            let result = catch_unwind(AssertUnwindSafe(|| {
                if uninstalls {
                    work.uninstall(delete_data, &progress)
                } else {
                    work.install(&choice, &progress)
                }
            }));
            let result = result.unwrap_or_else(|_| Err(unexpected()));
            mailbox.put(|inbox| inbox.result = Some(result));
        });
    }

    fn cancel(&self) {
        let running = self.state.borrow().running.clone();
        if let Some(running) = running {
            running.cancel();
        }
        self.change(Model::cancel);
    }

    /// Goes on to the page that tells how the work has ended.
    fn arrive(&self) {
        let result = {
            let mut ending = self.ending.borrow_mut();
            let is_ok = matches!(*ending, Some(Ok(())));
            // A hidden window does not move.
            if is_ok && self.moves() && self.state.borrow().progress.moves(self.now()) {
                return;
            }
            ending.take()
        };
        let Some(result) = result else {
            return;
        };
        let closing = {
            let mut state = self.state.borrow_mut();
            state.running = None;
            std::mem::take(&mut state.closing)
        };
        let canceled = result == Err(Problem::Canceled);
        self.change(|model| model.finish(result));
        if closing && canceled {
            self.close();
        }
    }

    /// Reads what other threads have told.
    fn news(&self) {
        let news = self.mailbox.take();
        if let Some(layers) = news.layers {
            self.folder.borrow_mut().receive(layers);
            self.redraw();
        }
        if let Some(start) = news.started {
            self.change(|model| {
                model.started(start);
                #[cfg(any(debug_assertions, feature = "simulate"))]
                if let Some(advance) = &self.advance {
                    advance(model);
                }
            });
        }
        if self.is_complete() {
            let now = self.now();
            self.state.borrow_mut().show_folder(now);
        }
        if let Some((step, done)) = news.progress {
            self.change(|model| model.report(step, done));
        }
        if let Some(result) = news.result {
            if result.is_ok() {
                // The bar arrives at its end before the page goes.
                self.change(|model| {
                    if let Some(step) = model.step() {
                        model.report(step, Some(1.0));
                    }
                });
            }
            self.ending.replace(Some(result));
            self.arrive();
        }
        if let Some(folder) = news.folder
            && !self.state.borrow().model.is_busy()
        {
            self.change(|model| model.set_folder(folder));
        }
        if let Some(opened) = news.opened {
            self.waiting.set(false);
            match opened {
                Ok(()) => self.close(),
                Err(error) => {
                    let code = format!("0x{:08X}", error.raw_os_error().unwrap_or_default());
                    self.change(|model| model.not_opened(code));
                }
            }
        }
    }

    /// Closes the window. An installation is canceled first; an uninstallation goes on.
    fn close(&self) {
        let (busy, uninstalls) = {
            let state = self.state.borrow();
            (state.model.is_busy(), state.model.uninstalls())
        };
        if !busy {
            // SAFETY: a plain call on the window of this thread.
            let _ = unsafe { DestroyWindow(self.handle) };
        } else if !uninstalls {
            self.state.borrow_mut().closing = true;
            self.cancel();
        }
    }

    fn apply_theme(&self) {
        let theme = self.fixed_theme.unwrap_or_else(environment::theme);
        {
            let mut state = self.state.borrow_mut();
            state.theme = theme;
            state.still = environment::reduces_motion();
            let folder = &mut self.folder.borrow_mut();
            paint(folder, &self.mailbox, state.scale, theme);
        }
        decorate(self.handle, &theme);
        self.redraw();
    }

    /// Sizes the window for its monitor: where Windows has `moved` it, or in the middle.
    fn place(&self, moved: Option<RECT>) {
        let (scale, area) = scale_of(self.handle, moved.as_ref(), self.fixed_scale);
        {
            let mut state = self.state.borrow_mut();
            state.scale = scale;
            let folder = &mut self.folder.borrow_mut();
            paint(folder, &self.mailbox, scale, state.theme);
        }
        place(self.handle, moved, scale, area);
    }

    /// The place of a point on the screen, in the units of the layout.
    fn unit_point(&self, point: LPARAM) -> (f32, f32) {
        let mut point = POINT {
            x: i32::from(point.0 as i16),
            y: i32::from((point.0 >> 16) as i16),
        };
        // SAFETY: `point` lives until the call returns.
        let _ = unsafe { ScreenToClient(self.handle, &mut point) };
        let scale = self.state.borrow().scale;
        (point.x as f32 / scale, point.y as f32 / scale)
    }

    fn hit(&self, point: LPARAM) -> u32 {
        let (x, y) = self.unit_point(point);
        // The buttons also react above themselves, up to the edge of the screen.
        let over = |button: super::canvas::Rect| {
            (button.x..button.right()).contains(&x) && (0.0..button.bottom()).contains(&y)
        };
        if over(close_button()) {
            HTCLOSE
        } else if over(minimize_button()) {
            HTMINBUTTON
        } else if !(0.0..WIDTH).contains(&x) || !(0.0..HEIGHT).contains(&y) {
            HTBORDER
        } else if y < TITLE_BAR {
            HTCAPTION
        } else {
            HTCLIENT
        }
    }

    /// `None` leaves a message to Windows.
    fn message(&self, message: u32, w: WPARAM, l: LPARAM) -> Option<LRESULT> {
        const DONE: Option<LRESULT> = Some(LRESULT(0));
        match message {
            WM_ACT => {
                if let Some(Part::Control(action)) = PARTS.get(w.0) {
                    self.act(*action);
                }
                DONE
            }
            WM_NEWS => {
                self.news();
                DONE
            }
            WM_COMMAND if l.0 != 0 && (w.0 >> 16) as u32 == BN_CLICKED => {
                // Later, because a screen reader may press a button at any time.
                let index = (w.0 & 0xffff).wrapping_sub(1);
                // SAFETY: posts a message to the window of this thread.
                let _ =
                    unsafe { PostMessageW(Some(self.handle), WM_ACT, WPARAM(index), LPARAM(0)) };
                DONE
            }
            WM_ERASEBKGND => Some(LRESULT(1)),
            WM_PAINT => {
                let mut paint = PAINTSTRUCT::default();
                // SAFETY: `paint` outlives both calls.
                unsafe {
                    let context = BeginPaint(self.handle, &mut paint);
                    self.paint(self.handle, context);
                    let _ = EndPaint(self.handle, &paint);
                }
                DONE
            }
            WM_PRINTCLIENT => {
                self.paint(self.handle, HDC(w.0 as *mut _));
                DONE
            }
            WM_NCHITTEST => Some(LRESULT(self.hit(l) as isize)),
            WM_NCMOUSEMOVE | WM_NCMOUSELEAVE | WM_MOUSEMOVE | WM_MOUSELEAVE => {
                let spot = match message {
                    WM_NCMOUSEMOVE => title_button(w),
                    _ => None,
                };
                for button in [Spot::Minimize, Spot::Close] {
                    self.hover(button, spot == Some(button));
                }
                let later = spot == Some(Spot::Close) && !self.state.borrow().can_close();
                self.point_at(match message {
                    WM_MOUSEMOVE => self.hint_at(l),
                    _ => later.then_some(Hint::Close),
                });
                if spot.is_some() || message == WM_MOUSEMOVE {
                    let mut track = TRACKMOUSEEVENT {
                        cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                        dwFlags: match message {
                            WM_MOUSEMOVE => TME_LEAVE,
                            _ => TME_LEAVE | TME_NONCLIENT,
                        },
                        hwndTrack: self.handle,
                        dwHoverTime: 0,
                    };
                    // SAFETY: `track` lives until the call returns.
                    let _ = unsafe { TrackMouseEvent(&mut track) };
                }
                if spot.is_none() {
                    self.press_title(None);
                }
                None
            }
            WM_NCLBUTTONDOWN | WM_NCLBUTTONDBLCLK => {
                // Windows would draw its own buttons.
                let spot = title_button(w)?;
                self.press_title(Some(spot));
                DONE
            }
            WM_NCLBUTTONUP => {
                let spot = title_button(w)?;
                let pressed = self.state.borrow().pressed == Some(spot);
                self.press_title(None);
                if pressed {
                    let command = match spot {
                        Spot::Minimize => SC_MINIMIZE,
                        _ => SC_CLOSE,
                    };
                    // SAFETY: posts a message to the window of this thread.
                    let _ = unsafe {
                        PostMessageW(
                            Some(self.handle),
                            WM_SYSCOMMAND,
                            WPARAM(command as usize),
                            LPARAM(0),
                        )
                    };
                }
                DONE
            }
            // Alt alone would open the menu that this window does not have.
            WM_SYSCOMMAND if w.0 as u32 & 0xfff0 == SC_KEYMENU && l.0 == 0 => DONE,
            WM_CLOSE => {
                self.close();
                DONE
            }
            WM_ACTIVATE => {
                let active = w.0 & 0xffff != WA_INACTIVE as usize;
                if active {
                    // SAFETY: a plain call on a control of this thread.
                    let _ = unsafe { SetFocus(Some(self.focus.get())) };
                }
                Some(LRESULT(0))
            }
            WM_DPICHANGED => {
                // SAFETY: Windows passes a rectangle with this message.
                let area = unsafe { *(l.0 as *const RECT) };
                self.place(Some(area));
                self.show_controls();
                self.redraw();
                DONE
            }
            WM_SETTINGCHANGE | WM_THEMECHANGED | WM_SYSCOLORCHANGE => {
                self.apply_theme();
                None
            }
            WM_ENTERSIZEMOVE | WM_ENTERMENULOOP => {
                // SAFETY: a plain call on the window of this thread.
                unsafe { SetTimer(Some(self.handle), FRAME_TIMER, USER_TIMER_MINIMUM, None) };
                None
            }
            WM_EXITSIZEMOVE | WM_EXITMENULOOP => {
                // SAFETY: a plain call on the window of this thread.
                let _ = unsafe { KillTimer(Some(self.handle), FRAME_TIMER) };
                None
            }
            WM_TIMER if w.0 == TIP_TIMER => {
                // SAFETY: a plain call on the window of this thread.
                let _ = unsafe { KillTimer(Some(self.handle), TIP_TIMER) };
                let pointed = self.state.borrow().pointed;
                self.explain(pointed);
                DONE
            }
            #[cfg(any(debug_assertions, feature = "simulate"))]
            WM_TIMER if w.0 == MEASURE_TIMER => {
                self.go_on();
                DONE
            }
            WM_TIMER if w.0 == FRAME_TIMER => {
                self.arrive();
                if self.moves() {
                    self.draw_now();
                }
                DONE
            }
            WM_DESTROY => {
                // SAFETY: posts a message to this thread.
                unsafe { PostQuitMessage(0) };
                DONE
            }
            _ => None,
        }
    }

    fn press_title(&self, spot: Option<Spot>) {
        let mut state = self.state.borrow_mut();
        let ours = |spot| matches!(spot, Some(Spot::Minimize | Spot::Close));
        if state.pressed != spot && (ours(state.pressed) || ours(spot)) {
            state.pressed = spot;
            drop(state);
            self.redraw();
        }
    }
}

/// How long until the screen takes its next picture. `DwmFlush` waits for that too, but when it
/// is called a few milliseconds after a picture, as here after drawing, it often lets the next
/// one pass and waits for the one after that.
fn until_next_picture() -> Option<Duration> {
    let mut screen = DWM_TIMING_INFO {
        cbSize: size_of::<DWM_TIMING_INFO>() as u32,
        ..Default::default()
    };
    let (mut now, mut second) = (0, 0);
    // SAFETY: plain calls; every value lives until its call returns.
    unsafe {
        DwmGetCompositionTimingInfo(HWND::default(), &mut screen).ok()?;
        QueryPerformanceCounter(&mut now).ok()?;
        QueryPerformanceFrequency(&mut second).ok()?;
    }
    let left = left_of(now, screen.qpcVBlank as i64, screen.qpcRefreshPeriod as i64)?;
    Some(Duration::from_secs_f64(left as f64 / second as f64))
}

/// From `now` until the next of the moments that are `period` apart, one of which is `known`.
fn left_of(now: i64, known: i64, period: i64) -> Option<i64> {
    Some(period - (now - known).checked_rem_euclid(period)?)
}

/// The colours of the frame around the window, which Windows draws.
fn decorate(window: HWND, theme: &Theme) {
    const DEFAULT_BORDER: u32 = 0xFFFF_FFFF;
    let border: u32 = match (theme.high_contrast, theme.dark) {
        (true, _) => DEFAULT_BORDER,
        // As the windows of the application.
        (_, true) => 0x003C_3F40,
        (_, false) => 0xFFFF_FFFE,
    };
    attribute(
        window,
        DWMWA_USE_IMMERSIVE_DARK_MODE,
        &BOOL::from(theme.dark),
    );
    attribute(window, DWMWA_BORDER_COLOR, &border);
}

fn attribute<T>(window: HWND, attribute: DWMWINDOWATTRIBUTE, value: &T) {
    // SAFETY: callers pass the type that the attribute has. Older versions of Windows refuse the
    // ones they do not know.
    unsafe {
        let _ = DwmSetWindowAttribute(
            window,
            attribute,
            (&raw const *value).cast(),
            size_of::<T>() as u32,
        );
    }
}

/// Sizes the window for its scaling: where Windows has `moved` it, or in the middle of `area`.
fn place(window: HWND, moved: Option<RECT>, scale: f32, area: Option<RECT>) {
    let (width, height) = pixels(scale);
    // SAFETY: plain calls on the window of this thread.
    unsafe {
        let (side, bottom) = frame(GetDpiForWindow(window).max(96));
        let (width, height) = (width + 2 * side, height + bottom);
        let (x, y, still) = match (moved, area) {
            (Some(moved), _) => (moved.left, moved.top, SET_WINDOW_POS_FLAGS(0)),
            (None, Some(area)) => (
                (area.left + area.right - width) / 2,
                (area.top + area.bottom - height) / 2,
                SET_WINDOW_POS_FLAGS(0),
            ),
            (None, None) => (0, 0, SWP_NOMOVE),
        };
        let flags = SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED | still;
        let _ = SetWindowPos(window, None, x, y, width, height, flags);
    }
}

/// Shows the window with nothing but its background, which needs only what Windows has loaded
/// for every program.
fn show_empty(window: HWND, theme: &Theme) {
    let color = theme.colors.content;
    // SAFETY: plain calls on the window of this thread; what is created is freed.
    unsafe {
        attribute(window, DWMWA_CLOAK, &BOOL(1));
        let _ = ShowWindow(window, SW_SHOWNORMAL);
        let mut all = RECT::default();
        let _ = GetClientRect(window, &mut all);
        let brush = CreateSolidBrush(COLORREF(u32::from_le_bytes([color.r, color.g, color.b, 0])));
        let context = GetDC(Some(window));
        FillRect(context, &all, brush);
        ReleaseDC(Some(window), context);
        let _ = DeleteObject(brush.into());
        attribute(window, DWMWA_CLOAK, &BOOL(0));
        let _ = SetForegroundWindow(window);
    }
}

/// Opens a page or a folder on a thread of its own, since starting another program may take a
/// while.
fn open(what: HSTRING) {
    std::thread::spawn(move || {
        // SAFETY: plain calls; the text lives until they return.
        unsafe {
            if CoInitializeEx(None, COINIT_APARTMENTTHREADED).is_err() {
                return;
            }
            ShellExecuteW(None, w!("open"), &what, None, None, SW_SHOWNORMAL);
            CoUninitialize();
        }
    });
}

fn unexpected() -> Problem {
    Problem::Other {
        code: UNEXPECTED.to_owned(),
    }
}

/// Has the folder painted for this scaling and theme, unless that has happened already.
fn paint(folder: &mut Folder, mailbox: &Mailbox, scale: f32, theme: Theme) {
    if !folder.needs(scale, &theme) {
        return;
    }
    let mailbox = mailbox.clone();
    std::thread::spawn(move || {
        // Without the picture the window still works.
        if let Ok(layers) = Layers::paint(scale, &theme) {
            reached("folder");
            mailbox.put(|inbox| inbox.layers = Some(layers));
        }
    });
}

fn is_announced(part: Part) -> bool {
    matches!(part, Part::Title | Part::Text)
}

fn title_button(hit: WPARAM) -> Option<Spot> {
    match hit.0 as u32 {
        HTMINBUTTON => Some(Spot::Minimize),
        HTCLOSE => Some(Spot::Close),
        _ => None,
    }
}

/// The scaling for the window on its monitor, or on the one where Windows has `moved` it, and
/// the part of that monitor that windows can use.
fn scale_of(window: HWND, moved: Option<&RECT>, fixed: Option<f32>) -> (f32, Option<RECT>) {
    let mut monitor = MONITORINFO {
        cbSize: size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    // SAFETY: plain calls; every structure lives until its call returns.
    let (dpi, area) = unsafe {
        let on = match moved {
            Some(moved) => MonitorFromRect(moved, MONITOR_DEFAULTTONEAREST),
            None => MonitorFromWindow(window, MONITOR_DEFAULTTONEAREST),
        };
        let found = GetMonitorInfoW(on, &mut monitor).as_bool();
        (
            GetDpiForWindow(window).max(96),
            found.then_some(monitor.rcWork),
        )
    };
    let area = area.filter(|area| area.right > area.left && area.bottom > area.top);
    let scale = fixed.unwrap_or(dpi as f32 / 96.0);
    let scale = area.map_or(scale, |area| {
        fitting(scale, area.right - area.left, area.bottom - area.top)
    });
    (scale, area)
}

/// The largest scaling up to `scale` with which the window is on the screen in full.
fn fitting(scale: f32, width: i32, height: i32) -> f32 {
    scale
        .min(width as f32 * ROOM / WIDTH)
        .min(height as f32 * ROOM / HEIGHT)
}

fn pixels(scale: f32) -> (i32, i32) {
    let size = |length: f32| (length * scale).round() as i32;
    (size(WIDTH), size(HEIGHT))
}

/// Width of the invisible frame at the sides and at the bottom.
fn frame(dpi: u32) -> (i32, i32) {
    // SAFETY: plain calls.
    let edge = |metric| unsafe {
        GetSystemMetricsForDpi(metric, dpi) + GetSystemMetricsForDpi(SM_CXPADDEDBORDER, dpi)
    };
    (edge(SM_CXSIZEFRAME), edge(SM_CYSIZEFRAME))
}

fn create(title: &str) -> Result<(HINSTANCE, HWND)> {
    const CLASS: windows::core::PCWSTR = w!("GoodFiles.Setup");
    // SAFETY: plain calls; every argument lives until its call returns.
    unsafe {
        let instance: HINSTANCE = GetModuleHandleW(None)?.into();
        let _ = InitCommonControlsEx(&INITCOMMONCONTROLSEX {
            dwSize: size_of::<INITCOMMONCONTROLSEX>() as u32,
            dwICC: ICC_STANDARD_CLASSES | ICC_PROGRESS_CLASS,
        });
        // A second call in one process fails, and the class stays.
        RegisterClassExW(&WNDCLASSEXW {
            cbSize: size_of::<WNDCLASSEXW>() as u32,
            lpfnWndProc: Some(procedure),
            hInstance: instance,
            hCursor: LoadCursorW(None, IDC_ARROW)?,
            lpszClassName: CLASS,
            ..Default::default()
        });
        // On the monitor where the person started it.
        let mut at = POINT::default();
        let _ = GetCursorPos(&mut at);
        // The frame gives the window its shadow and round corners; it cannot be dragged.
        let style = WS_OVERLAPPEDWINDOW & !WS_MAXIMIZEBOX | WS_CLIPCHILDREN;
        let handle = CreateWindowExW(
            WINDOW_EX_STYLE(0),
            CLASS,
            &HSTRING::from(title),
            style,
            at.x,
            at.y,
            0,
            0,
            None,
            None,
            Some(instance),
            None,
        )?;
        let menu = GetSystemMenu(handle, false);
        for command in [SC_SIZE, SC_MAXIMIZE] {
            let _ = DeleteMenu(menu, command, MF_BYCOMMAND);
        }
        Ok((instance, handle))
    }
}

unsafe extern "system" fn procedure(handle: HWND, message: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    // SAFETY: Windows passes what belongs to each message.
    unsafe {
        match message {
            WM_NCCALCSIZE if w.0 != 0 => {
                // Leaves the frame at the sides and takes the title bar away, as the windows
                // of the application do.
                let (side, bottom) = frame(GetDpiForWindow(handle).max(96));
                let area = &mut (*(l.0 as *mut NCCALCSIZE_PARAMS)).rgrc[0];
                area.left += side;
                area.right -= side;
                area.bottom -= bottom;
                return LRESULT(0);
            }
            WM_GETMINMAXINFO => {
                // Smaller than Windows allows for windows with a title bar.
                (*(l.0 as *mut MINMAXINFO)).ptMinTrackSize = POINT::default();
                return LRESULT(0);
            }
            _ => {}
        }
        current()
            .filter(|window| window.handle == handle)
            .and_then(|window| window.message(message, w, l))
            .unwrap_or_else(|| DefWindowProcW(handle, message, w, l))
    }
}

#[cfg(test)]
mod tests;
