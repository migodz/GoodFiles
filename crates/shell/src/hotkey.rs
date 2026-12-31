//! The shortcut that works in every application.
//!
//! Windows sends it to a window. That window is never shown and has a thread of its own, so
//! that a busy window of the application delays nothing.

mod keys;

use crate::desktop::Desktop;
use crate::items;
use gf_contracts::shell::{
    GetGlobalShortcut, GlobalShortcutPressed, GlobalShortcutState, SetGlobalShortcut,
};
use gf_contracts::{Empty, ErrorCode, ErrorInfo};
use gf_runtime::{Builder, Context, Result, WeakContext};
use keys::Chord;
use std::cell::RefCell;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, mpsc};
use windows::Win32::Foundation::{ERROR_HOTKEY_ALREADY_REGISTERED, HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    HOT_KEY_MODIFIERS, MOD_NOREPEAT, RegisterHotKey, UnregisterHotKey,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GetMessageW, HWND_MESSAGE,
    MSG, PostMessageW, PostQuitMessage, RegisterClassW, SendMessageW, WINDOW_EX_STYLE,
    WINDOW_STYLE, WM_APP, WM_CLOSE, WM_DESTROY, WM_HOTKEY, WNDCLASSW,
};
use windows::core::{HRESULT, w};

/// Until the person chooses another one or turns it off (feature 10.18).
const DEFAULT: &str = "Ctrl+Alt+F";
/// `WPARAM` is the number of the shortcut, `LPARAM` the keys. Answers with an `HRESULT`.
const WM_REGISTER: u32 = WM_APP + 1;
const WM_UNREGISTER: u32 = WM_APP + 2;

pub struct Hotkey {
    /// The shortcut, or nothing when it is turned off.
    file: PathBuf,
    desktop: Arc<dyn Desktop>,
    state: Mutex<State>,
}

#[derive(Default)]
struct State {
    /// The file has been read.
    known: bool,
    chord: Option<Chord>,
    /// Number under which Windows knows the shortcut.
    active: Option<usize>,
    window: Option<Window>,
    stopped: bool,
}

impl Hotkey {
    pub fn new(file: PathBuf, desktop: Arc<dyn Desktop>) -> Self {
        Self {
            file,
            desktop,
            state: Mutex::default(),
        }
    }

    pub fn register(self: &Arc<Self>, builder: &mut Builder) {
        let own = self.clone();
        builder.command::<GetGlobalShortcut>(move |context, _| Ok(own.get(context)));
        let own = self.clone();
        builder.ordered::<SetGlobalShortcut>(
            "shell.hotkey",
            |_| 0,
            move |context, params| {
                let chord = match params.shortcut {
                    Some(text) => Some(Chord::parse(&text).ok_or(ErrorCode::InvalidRequest)?),
                    None => None,
                };
                own.set(context, chord)?;
                Ok(Empty {})
            },
        );
    }

    /// Does not wait for the disk.
    pub fn start(self: &Arc<Self>, context: &Context) {
        let (own, context) = (self.clone(), context.downgrade());
        std::thread::spawn(move || {
            if let Some(context) = context.upgrade() {
                own.get(&context);
            }
        });
    }

    pub fn stop(&self) {
        let mut state = self.lock();
        state.stopped = true;
        state.active = None;
        state.window = None;
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Tries again when another application had the shortcut, because it may have ended.
    fn get(&self, context: &Context) -> GlobalShortcutState {
        let mut state = self.lock();
        self.read(&mut state);
        if let (Some(chord), None) = (state.chord, state.active) {
            state.active = self.activate(&mut state, context, chord, 1).ok();
        }
        GlobalShortcutState {
            shortcut: state.chord.map(|chord| chord.to_string()),
            active: state.active.is_some(),
        }
    }

    fn set(&self, context: &Context, chord: Option<Chord>) -> Result<()> {
        let mut state = self.lock();
        self.read(&mut state);
        let before = state.active;
        let same = before.is_some() && chord == state.chord;
        let active = match chord {
            Some(_) if same => before,
            // Under another number, so that the previous one stays when this fails.
            Some(chord) => {
                let number = if before == Some(1) { 2 } else { 1 };
                Some(self.activate(&mut state, context, chord, number)?)
            }
            None => None,
        };
        let stored = self.write(chord);
        let gone = if stored.is_ok() { before } else { active };
        if let (Some(gone), Some(window), false) = (gone, &state.window, same) {
            window.send(WM_UNREGISTER, gone, 0);
        }
        stored?;
        (state.chord, state.active) = (chord, active);
        Ok(())
    }

    fn activate(
        &self,
        state: &mut State,
        context: &Context,
        chord: Chord,
        number: usize,
    ) -> Result<usize> {
        if state.stopped {
            return Err(ErrorCode::Unavailable.into());
        }
        if state.window.is_none() {
            let pressed = Pressed {
                context: context.downgrade(),
                desktop: self.desktop.clone(),
            };
            state.window = Some(Window::open(pressed)?);
        }
        let window = state.window.as_ref().ok_or(ErrorCode::Internal)?;
        let result = HRESULT(window.send(WM_REGISTER, number, chord.packed()) as i32);
        if result == ERROR_HOTKEY_ALREADY_REGISTERED.to_hresult() {
            return Err(ErrorCode::AlreadyExists.into());
        }
        result.ok().map_err(|cause| items::error(&cause))?;
        Ok(number)
    }

    /// A file that makes no sense is like none.
    fn read(&self, state: &mut State) {
        if state.known {
            return;
        }
        state.known = true;
        let stored = std::fs::read_to_string(&self.file).ok();
        state.chord = match stored.as_deref().map(str::trim) {
            Some("") => None,
            Some(text) => Chord::parse(text).or_else(|| Chord::parse(DEFAULT)),
            None => Chord::parse(DEFAULT),
        };
    }

    fn write(&self, chord: Option<Chord>) -> Result<()> {
        let text = chord.map(|chord| chord.to_string()).unwrap_or_default();
        let new = self.file.with_extension("new");
        let folder = self.file.parent().unwrap_or(&self.file);
        std::fs::create_dir_all(folder)
            .and_then(|()| std::fs::write(&new, text))
            .and_then(|()| std::fs::rename(&new, &self.file))
            .map_err(|cause| ErrorInfo::from_io(&cause))
    }
}

/// Closed when it is dropped. The shortcuts go with it.
struct Window(isize);

impl Window {
    fn open(pressed: Pressed) -> Result<Self> {
        let (done, opened) = mpsc::sync_channel(1);
        std::thread::spawn(move || {
            PRESSED.with_borrow_mut(|own| *own = Some(pressed));
            let window = create();
            let made = window.is_ok();
            let _ = done.send(window.map(|window| window.0 as isize));
            if made {
                let mut message = MSG::default();
                // SAFETY: `message` lives until the calls return.
                unsafe {
                    while GetMessageW(&mut message, None, 0, 0).0 > 0 {
                        DispatchMessageW(&message);
                    }
                }
            }
        });
        let window = opened.recv().map_err(|_| ErrorCode::Internal)?;
        window.map(Self).map_err(|cause| items::error(&cause))
    }

    fn send(&self, message: u32, wide: usize, long: isize) -> isize {
        let window = HWND(self.0 as *mut _);
        // SAFETY: our own window with messages of our own; they carry numbers alone.
        unsafe { SendMessageW(window, message, Some(WPARAM(wide)), Some(LPARAM(long))) }.0
    }
}

impl Drop for Window {
    fn drop(&mut self) {
        let window = Some(HWND(self.0 as *mut _));
        // SAFETY: a plain call. The window is there until it gets this message.
        let _ = unsafe { PostMessageW(window, WM_CLOSE, WPARAM(0), LPARAM(0)) };
    }
}

/// What happens when the shortcut is pressed.
struct Pressed {
    context: WeakContext,
    desktop: Arc<dyn Desktop>,
}

impl Pressed {
    fn tell(&self) {
        if let Some(window) = self.desktop.show(None)
            && let Some(context) = self.context.upgrade()
        {
            context
                .for_window(window)
                .emit_to_window(GlobalShortcutPressed {});
        }
    }
}

thread_local! {
    /// Of the thread with the window.
    static PRESSED: RefCell<Option<Pressed>> = const { RefCell::new(None) };
}

fn create() -> windows::core::Result<HWND> {
    let class = WNDCLASSW {
        lpfnWndProc: Some(receive),
        lpszClassName: w!("GoodFiles.Shortcut"),
        ..Default::default()
    };
    let (none, style, parent) = (WINDOW_EX_STYLE(0), WINDOW_STYLE(0), Some(HWND_MESSAGE));
    let name = class.lpszClassName;
    // SAFETY: `class` lives until the call returns; it may exist already.
    unsafe {
        RegisterClassW(&class);
        CreateWindowExW(
            none, name, None, style, 0, 0, 0, 0, parent, None, None, None,
        )
    }
}

extern "system" fn receive(window: HWND, message: u32, wide: WPARAM, long: LPARAM) -> LRESULT {
    match message {
        WM_REGISTER => {
            let modifiers = HOT_KEY_MODIFIERS((long.0 >> 16) as u32) | MOD_NOREPEAT;
            let key = long.0 as u32 & 0xFFFF;
            // SAFETY: our own window, on its thread.
            let result = unsafe { RegisterHotKey(Some(window), wide.0 as i32, modifiers, key) };
            LRESULT(result.map_or_else(|cause| cause.code().0 as isize, |()| 0))
        }
        WM_UNREGISTER => {
            // SAFETY: as above.
            let _ = unsafe { UnregisterHotKey(Some(window), wide.0 as i32) };
            LRESULT(0)
        }
        WM_HOTKEY => {
            PRESSED.with(|pressed| {
                if let Ok(pressed) = pressed.try_borrow()
                    && let Some(pressed) = &*pressed
                {
                    pressed.tell();
                }
            });
            LRESULT(0)
        }
        WM_CLOSE => {
            // SAFETY: our own window, on its thread.
            let _ = unsafe { DestroyWindow(window) };
            LRESULT(0)
        }
        WM_DESTROY => {
            // SAFETY: ends the loop of this thread.
            unsafe { PostQuitMessage(0) };
            LRESULT(0)
        }
        // SAFETY: passes on what Windows sent.
        _ => unsafe { DefWindowProcW(window, message, wide, long) },
    }
}

#[cfg(test)]
mod tests;
