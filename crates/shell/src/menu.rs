//! Context menus of Windows. They load extensions of other applications, which happens only in
//! a separate process: one that crashes or hangs costs a menu and not the application.

mod calls;
mod entries;
mod open;
mod own;
mod picture;

use crate::items;
use calls::{Opening, ReadMenu, Subject};
use gf_contracts::shell::{DriveRemoval, GetMenu, MenuParams, RemovalPhase, ShellMenu};
use gf_runtime::{Builder, CancelToken, Context, Module, Result, WindowId};
use gf_worker::{Answer, Failure, Profile, Services, Worker, Workers};
use open::Open;
use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;
use windows::Win32::System::Com::IDataObject;
use windows::Win32::UI::Shell::IContextMenu;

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
    let menu = RefCell::new(None::<Open>);
    services.add::<ReadMenu>(move |task, params| {
        // The one before goes first, so that an extension never has two.
        menu.replace(None);
        let open = Open::new(&params.subject, through, task)?;
        let verbs = open.read();
        menu.replace(Some(open));
        Ok(verbs.into())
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
        builder.on::<DriveRemoval>(move |_, removal| {
            if removal.phase == RemovalPhase::Requested {
                menus.let_go();
            }
        });
    }

    pub(crate) fn forget(&self, window: WindowId) {
        if let Some(window) = self.windows().remove(&window) {
            window.reading.cancel();
        }
    }

    pub(crate) fn end(&self) {
        for (_, window) in self.windows().drain() {
            window.reading.cancel();
        }
    }

    /// Extensions keep files open that they have looked at. Processes without a call end now.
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
    fn enter(&self, context: &Context) -> CancelToken {
        let token = CancelToken::new();
        let mut windows = self.windows();
        let window = windows.entry(context.window()).or_default();
        std::mem::replace(&mut window.reading, token.clone()).cancel();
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
        let cancel = self.enter(context);
        let subject = subject(context, params)?;
        let opening = Opening { subject };
        let (_, verbs) = first(&self.workers(), &cancel, |worker| {
            worker.call::<ReadMenu>(&opening, &cancel)
        })?;
        cancel.check()?;
        Ok(ShellMenu {
            menu: self.number(),
            verbs,
        })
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
