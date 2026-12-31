//! Context menus of Windows. They load extensions of other applications, which happens only in
//! a separate process: one that crashes or hangs costs a menu and not the application.

mod calls;
mod entries;
mod open;
mod own;
mod picture;

#[cfg(test)]
mod tests;

use crate::execute::handle;
use crate::items;
use calls::{
    Chosen, OpenMenu, Opening, Owner, Ran, ReadMenu, RunEntry, Running, Subject, TrackMenu,
};
use gf_contracts::shell::{
    DriveRemoval, GetMenu, InvokeMenu, MenuParams, RemovalPhase, ShellMenu, ShellVerb, ShowMenu,
    ShowSystemMenu, SystemMenuClosed,
};
use gf_contracts::{Empty, ErrorCode};
use gf_runtime::{Builder, CancelToken, Context, Module, Result, WindowId};
use gf_worker::{Answer, Failure, Profile, Services, Worker, Workers};
use open::{Extent, Open};
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;
use windows::Win32::Foundation::POINT;
use windows::Win32::Graphics::Gdi::ClientToScreen;
use windows::Win32::System::Com::IDataObject;
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::Shell::IContextMenu;
use windows::Win32::UI::WindowsAndMessaging::AllowSetForegroundWindow;

/// A command with an open dialog keeps its process.
const MOST: usize = 8;
/// A process without calls. The next menu is much faster when the extensions are loaded.
const IDLE: Duration = Duration::from_secs(60);

/// The functions of the separate process, for `Profile::Extensions`.
pub fn serve(services: &mut Services) {
    serve_through(services, |verbs, _| verbs);
}

/// What tests put in the place of a menu that Windows has made for these items. Wine, on which
/// some of them run, does not load extensions for its menus.
pub type Through = fn(IContextMenu, Option<&IDataObject>) -> IContextMenu;

pub fn serve_through(services: &mut Services, through: Through) {
    let kept = Rc::new(RefCell::new(None::<Open>));
    let menu = kept.clone();
    services.add::<ReadMenu>(move |task, params| {
        // The one before goes first, so that an extension never has two.
        menu.replace(None);
        let open = Open::new(params.number, &params.subject, Extent::Usual, through, task)?;
        let verbs = open.read();
        menu.replace(Some(open));
        Ok(verbs.into())
    });
    let menu = kept.clone();
    services.add::<OpenMenu>(move |task, params| {
        menu.replace(None);
        let open = Open::new(
            params.number,
            &params.subject,
            Extent::Complete,
            through,
            task,
        )?;
        menu.replace(Some(open));
        Ok(().into())
    });
    let menu = kept.clone();
    services.add::<TrackMenu>(move |_, owner| match &*menu.borrow() {
        Some(open) => Ok(open.show(&owner).into()),
        None => Err(ErrorCode::NotFound.into()),
    });
    services.add::<RunEntry>(move |_, params| match &*kept.borrow() {
        Some(open) if open.number == params.number => {
            open.run(params.entry, &params.owner)?;
            Ok(Ran::Done.into())
        }
        _ => Ok(Ran::Missing.into()),
    });
}

/// The menus of all windows. Works as a module of its own, which tests use.
pub struct Menus {
    workers: Mutex<Workers>,
    windows: Mutex<HashMap<WindowId, Window>>,
    last: AtomicU32,
}

#[derive(Default)]
struct Window {
    reading: CancelToken,
    showing: CancelToken,
    menu: Option<Arc<Known>>,
}

/// A menu that the interface has. The process that has built it may have ended since then.
struct Known {
    number: u32,
    subject: Subject,
    verbs: Vec<ShellVerb>,
}

impl Default for Menus {
    fn default() -> Self {
        Self::with(Workers::new(Profile::Extensions, MOST).idle_for(IDLE))
    }
}

impl Module for Menus {
    fn name(&self) -> &'static str {
        "shell"
    }

    fn register(self: Arc<Self>, builder: &mut Builder) {
        self.commands(builder);
    }

    fn window_closed(&self, window: WindowId) {
        self.forget(window);
    }

    fn stop(&self) {
        self.end();
    }
}

impl Menus {
    pub fn with(workers: Workers) -> Self {
        Self {
            workers: Mutex::new(workers),
            windows: Mutex::default(),
            last: AtomicU32::new(0),
        }
    }

    pub(crate) fn commands(self: &Arc<Self>, builder: &mut Builder) {
        let menus = self.clone();
        builder.command::<GetMenu>(move |context, params| menus.get(context, &params));
        let menus = self.clone();
        builder.command::<InvokeMenu>(move |context, params| {
            menus.invoke(context, params.menu, params.verb)?;
            Ok(Empty {})
        });
        let menus = self.clone();
        builder.command::<ShowMenu>(move |context, params| menus.show(context, params));
        let menus = self.clone();
        builder.on::<DriveRemoval>(move |_, removal| {
            if removal.phase == RemovalPhase::Requested {
                menus.let_go();
            }
        });
    }

    pub(crate) fn forget(&self, window: WindowId) {
        if let Some(window) = self.windows().remove(&window) {
            window.reading.cancel();
            window.showing.cancel();
        }
    }

    /// Commands that are running stay until their dialogs are closed.
    pub(crate) fn end(&self) {
        for (_, window) in self.windows().drain() {
            window.reading.cancel();
            window.showing.cancel();
        }
    }

    /// Extensions keep files open that they have looked at. Processes without a call end now;
    /// a menu that is used later is built again.
    fn let_go(&self) {
        for window in self.windows().values() {
            window.reading.cancel();
        }
        let mut workers = self.workers.lock().unwrap_or_else(PoisonError::into_inner);
        // With the same settings, but without the processes.
        let fresh = workers.clone().idle_for(IDLE);
        *workers = fresh;
    }

    fn windows(&self) -> MutexGuard<'_, HashMap<WindowId, Window>> {
        self.windows.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn workers(&self) -> Workers {
        let workers = self.workers.lock();
        workers.unwrap_or_else(PoisonError::into_inner).clone()
    }

    /// Ends the earlier request of the window, which nobody waits for any more.
    fn enter(&self, context: &Context, which: fn(&mut Window) -> &mut CancelToken) -> CancelToken {
        let token = CancelToken::new();
        let mut windows = self.windows();
        let place = which(windows.entry(context.window()).or_default());
        std::mem::replace(place, token.clone()).cancel();
        drop(windows);
        if context.window_closed() {
            self.forget(context.window());
        }
        token
    }

    fn number(&self) -> u32 {
        self.last.fetch_add(1, Ordering::Relaxed) + 1
    }

    fn get(&self, context: &Context, params: &MenuParams) -> Result<ShellMenu> {
        let cancel = self.enter(context, |window| &mut window.reading);
        let subject = subject(context, params)?;
        let number = self.number();
        let opening = Opening { number, subject };
        let (_, verbs) = first(&self.workers(), &cancel, |worker| {
            worker.call::<ReadMenu>(&opening, &cancel)
        })?;
        cancel.check()?;
        let menu = Known {
            number,
            subject: opening.subject,
            verbs: verbs.clone(),
        };
        if let Some(window) = self.windows().get_mut(&context.window()) {
            window.menu = Some(Arc::new(menu));
        }
        Ok(ShellMenu {
            menu: number,
            verbs,
        })
    }

    fn invoke(&self, context: &Context, number: u32, entry: u32) -> Result<()> {
        let known = self.windows().get(&context.window()).and_then(|window| {
            let menu = window.menu.as_ref()?;
            (menu.number == number).then(|| menu.clone())
        });
        let known = known.ok_or(ErrorCode::NotFound)?;
        let trail = trail(&known.verbs, entry).ok_or(ErrorCode::NotFound)?;
        let owner = owner(context, None)?;
        // Nobody can take a command back that may have begun.
        let never = CancelToken::new();
        let mut worker = self.workers().reserve(&never)?;
        allow_focus(&worker);
        let mut running = Running {
            number,
            entry,
            owner,
        };
        if worker.call::<RunEntry>(&running, &never)?.result == Ran::Done {
            return Ok(());
        }
        // The process with the menu has ended, or shows the menu of another window.
        let opening = Opening {
            number,
            subject: known.subject.clone(),
        };
        let verbs = worker.call::<ReadMenu>(&opening, &never)?.result;
        running.entry = follow(&verbs, &trail).ok_or(ErrorCode::NotFound)?;
        match worker.call::<RunEntry>(&running, &never)?.result {
            Ran::Done => Ok(()),
            Ran::Missing => Err(ErrorCode::Internal.into()),
        }
    }

    fn show(&self, context: &Context, params: ShowSystemMenu) -> Result<SystemMenuClosed> {
        let cancel = self.enter(context, |window| &mut window.showing);
        let owner = owner(context, Some((params.x, params.y)))?;
        let subject = subject(
            context,
            &MenuParams {
                items: params.items,
                folder: params.folder,
            },
        )?;
        let number = self.number();
        let opening = Opening { number, subject };
        let (mut worker, ()) = first(&self.workers(), &cancel, |worker| {
            worker.call::<OpenMenu>(&opening, &cancel)
        })?;
        allow_focus(&worker);
        let command = match worker.call::<TrackMenu>(&owner, &cancel)?.result {
            Chosen::Nothing => None,
            Chosen::Ours(command) => Some(command),
            Chosen::Entry(entry) => {
                let running = Running {
                    number,
                    entry,
                    owner,
                };
                // Its dialogs may stay open for long after the menu.
                std::thread::spawn(move || {
                    let _ = worker.call::<RunEntry>(&running, &CancelToken::new());
                });
                None
            }
        };
        Ok(SystemMenuClosed { command })
    }
}

/// The first call for a menu. When a process crashes that has had other menus, one of those may
/// be the cause, so a new one tries again.
fn first<T>(
    workers: &Workers,
    cancel: &CancelToken,
    call: impl Fn(&mut Worker) -> std::result::Result<Answer<T>, Failure>,
) -> Result<(Worker, T)> {
    let mut worker = workers.reserve(cancel)?;
    let used = worker.used();
    let mut answer = call(&mut worker);
    if used && matches!(answer, Err(Failure::Crashed)) {
        // Its place is needed.
        drop(worker);
        worker = workers.reserve_new(cancel)?;
        answer = call(&mut worker);
    }
    Ok((worker, answer?.result))
}

fn subject(context: &Context, params: &MenuParams) -> Result<Subject> {
    let paths = match params.items.as_slice() {
        [] => Vec::new(),
        items => items::paths(context, items)?,
    };
    let folder = params.folder.as_ref().filter(|folder| !folder.is_empty());
    let folder = folder.map(|folder| {
        let path = folder.clone();
        context.path_of(&gf_contracts::ItemRef::Path { path })
    });
    Subject::new(&paths, folder.transpose()?)
}

/// The window that asks, and a place in it in CSS pixels; its corner without one.
fn owner(context: &Context, place: Option<(f64, f64)>) -> Result<Owner> {
    context.on_window_thread(move |window| {
        let (x, y) = place.unwrap_or_default();
        // SAFETY: plain calls; `point` lives until they return and stays as it is without a
        // window.
        unsafe {
            let scale = f64::from(GetDpiForWindow(handle(window)).max(96)) / 96.0;
            let mut point = POINT {
                x: (x * scale).round() as i32,
                y: (y * scale).round() as i32,
            };
            let _ = ClientToScreen(handle(window), &mut point);
            Owner {
                window,
                x: point.x,
                y: point.y,
            }
        }
    })
}

/// Lets the windows of the process come to the front. Windows allows this only while one of
/// ours is there; otherwise their button in the taskbar flashes.
fn allow_focus(worker: &Worker) {
    if let Some(process) = worker.process_id() {
        // SAFETY: a plain call.
        let _ = unsafe { AllowSetForegroundWindow(process) };
    }
}

/// Labels on the way to an entry that can be used.
fn trail(verbs: &[ShellVerb], entry: u32) -> Option<Vec<String>> {
    verbs.iter().find_map(|verb| {
        let mut rest = if verb.children.is_empty() {
            (verb.id == entry && verb.enabled).then(Vec::new)?
        } else {
            trail(&verb.children, entry)?
        };
        rest.insert(0, verb.label.clone());
        Some(rest)
    })
}

/// The entry at the end of the way in a menu that was built again. Never another one: numbers
/// can change when a file has changed, and of two entries with the same labels nobody knows which
/// one it was.
fn follow(verbs: &[ShellVerb], trail: &[String]) -> Option<u32> {
    match ends(verbs, trail)[..] {
        [verb] if verb.enabled => Some(verb.id),
        _ => None,
    }
}

fn ends<'a>(verbs: &'a [ShellVerb], trail: &[String]) -> Vec<&'a ShellVerb> {
    let Some((label, rest)) = trail.split_first() else {
        return Vec::new();
    };
    let named = verbs.iter().filter(|verb| verb.label == *label);
    named
        .flat_map(|verb| match (rest, verb.children.as_slice()) {
            ([], []) => vec![verb],
            (rest, children) => ends(children, rest),
        })
        .collect()
}
