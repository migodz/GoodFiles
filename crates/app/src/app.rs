//! Puts the modules together and runs the window thread.

use crate::args::Args;
use crate::environment;
use crate::instance;
use crate::outbox::{Outbox, Outgoing};
use crate::prefs::Prefs;
use crate::reports;
use crate::state::{self, Store};
use crate::transfers::Transfers;
use crate::webview::Pages;
use crate::window::{self, Front, Kept, Start, Windows};
use gf_contracts::app::{
    CheckForUpdate, GetInfo, GetStart, GetUpdateStatus, GetWindows, MoveTabTo, OpenWindow,
    PerformWindowAction, RecordPerf, SaveSession, SetMaximizeButton, UpdateStatus, WindowAction,
};
use gf_contracts::ops::OperationStatus;
use gf_contracts::settings::SettingsChanged;
use gf_contracts::{Empty, ErrorCode};
use gf_runtime::{Builder, Context, Module, data_folder, perf};
use gf_shell::{APP_ID, Shell};
use std::process::ExitCode;
use std::sync::Arc;
use std::sync::mpsc::sync_channel;
use std::time::Duration;
use windows::Win32::UI::Shell::SetCurrentProcessExplicitAppUserModelID;
use windows::core::HSTRING;

/// Time for all modules together to finish what they write. A disk or another application that
/// does not answer must not keep the process alive: the next start waits for its end.
const STOP_LIMIT: Duration = Duration::from_secs(5);

/// Time to store a tab that moves, before its old window removes it. A disk that does not answer
/// must not keep it there.
const SAVE_LIMIT: Duration = Duration::from_secs(1);

pub fn run(args: Args) -> webview2_com::Result<ExitCode> {
    if std::env::var_os(PERF_LOG).is_some() {
        perf::keep();
    }
    perf::mark("app:main");
    if args.remove_integration {
        return Ok(remove_integration(gf_shell::undo_integration));
    }
    // Before there is a window; the shortcut in the Start menu has the same. Without it, Windows
    // groups windows by the path of the program, which changes with every version.
    // SAFETY: a plain call.
    let _ = unsafe { SetCurrentProcessExplicitAppUserModelID(&HSTRING::from(APP_ID)) };
    let outbox = Arc::new(Outbox::default());
    let awaited = !args.request.background && !args.request.quit;
    let start = Start::new(outbox.clone(), awaited);
    // Kept until the end, when everything is stored.
    let Some(instance) = instance::claim(&args.request) else {
        return Ok(ExitCode::SUCCESS);
    };
    if args.request.quit {
        // Who replaces the files must know when the other copy has not ended.
        return Ok(instance.map_or(ExitCode::FAILURE, |_| ExitCode::SUCCESS));
    }
    reports::watch(&data_folder());
    let transfers = Transfers::default();
    let file = data_folder().join("windows.json");
    // One small file, read before there is a window that could wait for it.
    let loaded = state::load(&file);
    // The copy in another session, or one that does not answer, may have the file.
    let reservation = instance.as_ref().and_then(|_| state::reserve(&file));
    let store = match &reservation {
        Some(_) => Store::new(file, &loaded),
        None => Store::nowhere(),
    };
    let pages = Pages::find(args.page);
    let name = instance::name();
    let kept = Kept {
        store: store.clone(),
        transfers: transfers.clone(),
    };
    let windows = Windows::new(start, pages, kept, &name)?;

    // Modules read their data while WebView2 starts; both take most of the time.
    windows.open_first(loaded.saved, args.request)?;
    let shell = Shell::with(Arc::new(Front(outbox.clone())));
    let drops = shell.drops();
    watch_formats(&outbox, &transfers);
    let runtime = Arc::new(modules(&outbox, transfers, shell).build(outbox.clone()));
    perf::mark("app:modules");
    windows.attach(runtime.clone(), drops);

    let result = windows.run();
    reports::reaches("the end");
    within(STOP_LIMIT, move || runtime.stop());
    store.finish(Duration::from_secs(3));
    write_perf_log();
    // In this order, so that the next copy finds the file free.
    drop(reservation);
    drop(instance);
    result.map(|()| match windows.start_failed() {
        true => ExitCode::FAILURE,
        false => ExitCode::SUCCESS,
    })
}

/// A drive that Windows formats in this process counts as a file operation: the message loop goes
/// on until it is done, so `STOP_LIMIT` does not cut it off.
fn watch_formats(outbox: &Arc<Outbox>, transfers: &Transfers) {
    let (outbox, transfers) = (outbox.clone(), transfers.clone());
    gf_shell::watch_unfinished(move |runs| {
        if transfers.formatting(runs) {
            outbox.push(Outgoing::Do(Box::new(window::transfers_finished)));
        }
    });
}

/// Without a window. The uninstaller calls this when no copy runs any more, and goes by the exit
/// code.
fn remove_integration(undo: impl FnOnce() -> gf_runtime::Result<()>) -> ExitCode {
    match undo() {
        Ok(()) => ExitCode::SUCCESS,
        Err(_) => ExitCode::FAILURE,
    }
}

/// Runs `task` and waits for it, but not longer than `limit`.
fn within(limit: Duration, task: impl FnOnce() + Send + 'static) {
    let (done, ended) = sync_channel::<()>(1);
    std::thread::spawn(move || {
        task();
        drop(done);
    });
    let _ = ended.recv_timeout(limit);
}

/// The first window has drawn its page, visible or in the background: this version works. The
/// launcher goes back to the one before when it does not hear of this in time; it is told here,
/// once it can be. Runs on the window thread, so it must not wait for the disk.
pub fn confirm_start() {
    perf::mark("app:confirmed");
}

/// Every module of the application. Order matters only for `start` and `stop`.
fn modules(outbox: &Arc<Outbox>, transfers: Transfers, shell: Shell) -> Builder {
    Builder::new()
        .module(App {
            outbox: outbox.clone(),
            transfers,
        })
        .module(gf_settings::Settings::new(
            data_folder().join("settings.json"),
        ))
        .module(gf_library::Library::default())
        .module(gf_browse::Browse::default())
        .module(gf_ops::Ops::default())
        .module(gf_search::Search::default())
        .module(gf_media::Media::default())
        .module(shell)
        .module(gf_ai::Ai::default())
        .module(gf_mcp::Mcp::default())
}

/// Names a file that receives all timing marks when the process ends. Without it none are kept.
const PERF_LOG: &str = "GOODFILES_PERF_LOG";

fn write_perf_log() {
    let Some(file) = std::env::var_os(PERF_LOG) else {
        return;
    };
    if let Ok(text) = serde_json::to_vec_pretty(&perf::take()) {
        let _ = std::fs::write(file, text);
    }
}

/// Windows, version and updates.
struct App {
    outbox: Arc<Outbox>,
    transfers: Transfers,
}

impl Module for App {
    fn name(&self) -> &'static str {
        "app"
    }

    fn register(self: Arc<Self>, builder: &mut Builder) {
        builder.command::<GetInfo>(|_, _| Ok(environment::info()));

        builder.command::<PerformWindowAction>(|context, params| {
            if params.action == WindowAction::Ready {
                perf::mark("app:ready");
            }
            context.on_window_thread(move |window| window::act(window, params.action))?;
            Ok(Empty {})
        });

        builder.command::<GetStart>(|context, _| window::answer_start(context));

        // In order, so that the last state of the tabs is the one that stays.
        builder.ordered::<SaveSession>(
            "app.session",
            |_| 0,
            |context, params| {
                context.on_window_thread(|window| window::save_session(window, params.session))?;
                Ok(Empty {})
            },
        );

        let outbox = self.outbox.clone();
        builder.command::<OpenWindow>(move |_, params| {
            outbox.push(Outgoing::Do(Box::new(|| window::open_another(params.path))));
            Ok(Empty {})
        });

        builder.command::<GetWindows>(|context, _| context.on_window_thread(window::open_windows));

        // In order, so that several tabs arrive in the one they had.
        builder.ordered::<MoveTabTo>(
            "app.moveTab",
            |_| 0,
            |context, params| {
                let store =
                    context.on_window_thread(|window| window::move_tab(window, params))??;
                store.finish(SAVE_LIMIT);
                Ok(Empty {})
            },
        );

        let (outbox, transfers) = (self.outbox.clone(), self.transfers.clone());
        builder.on::<OperationStatus>(move |_, status| {
            if transfers.note(&status) {
                outbox.push(Outgoing::Do(Box::new(window::transfers_finished)));
            }
        });

        builder.on::<SettingsChanged>(move |context, _| self.apply_settings(context));

        // In order, so that the last place is the one that counts.
        builder.ordered::<SetMaximizeButton>(
            "app.maximizeButton",
            |_| 0,
            |context, button| {
                let sizes = [button.x, button.y, button.width, button.height];
                if !sizes.iter().all(|size| (0.0..=1e6).contains(size)) {
                    return Err(ErrorCode::InvalidRequest.into());
                }
                context.on_window_thread(move |window| {
                    window::set_maximize_button(window, button);
                })?;
                Ok(Empty {})
            },
        );

        builder.command::<RecordPerf>(|context, params| {
            if !perf::kept() {
                return Ok(Empty {});
            }
            let start = context.on_window_thread(window::page_start_ms)?;
            for mut mark in params.marks {
                mark.at_ms += start;
                perf::record(mark);
            }
            Ok(Empty {})
        });

        // Updates are not part of this build yet.
        builder.command::<GetUpdateStatus>(|_, _| Ok(UpdateStatus::Idle));
        builder.command::<CheckForUpdate>(|_, _| Err(ErrorCode::Unavailable.into()));
    }

    fn start(&self, context: &Context) {
        let app = Self {
            outbox: self.outbox.clone(),
            transfers: self.transfers.clone(),
        };
        let context = context.clone();
        // The settings are read from the disk.
        std::thread::spawn(move || app.apply_settings(&context));
    }
}

impl App {
    fn apply_settings(&self, context: &Context) {
        let prefs = Prefs::read(context);
        self.outbox
            .push(Outgoing::Do(Box::new(move || window::set_prefs(prefs))));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::transfers::tests::status;
    use std::time::Instant;

    #[test]
    fn the_window_thread_hears_of_the_end_of_the_last_file_operation() {
        let outbox = Arc::new(Outbox::default());
        let transfers = Transfers::default();
        let app = App {
            outbox: outbox.clone(),
            transfers: transfers.clone(),
        };
        let runtime = Builder::new().module(app).build(outbox.clone());
        let tasks = || {
            let items = std::iter::from_fn(|| outbox.next());
            items.filter(|it| matches!(it, Outgoing::Do(_))).count()
        };
        // The settings come first, from a thread of their own.
        let settings = (0..500).any(|_| {
            std::thread::sleep(Duration::from_millis(10));
            tasks() == 1
        });
        assert!(settings);
        runtime.context().emit(status(1, "copy", "running"));
        assert!(transfers.unfinished());
        assert_eq!(tasks(), 0);
        runtime.context().emit(status(1, "copy", "done"));
        assert_eq!(tasks(), 1);
    }

    #[test]
    fn a_module_that_does_not_end_does_not_keep_the_application() {
        let start = Instant::now();
        within(Duration::from_millis(50), || {
            std::thread::sleep(Duration::from_secs(20))
        });
        assert!(start.elapsed() < Duration::from_secs(5));
        let start = Instant::now();
        within(Duration::from_secs(20), || {});
        assert!(start.elapsed() < Duration::from_secs(5));
    }

    #[test]
    fn the_uninstaller_learns_whether_everything_was_taken_back() {
        let code = |result| format!("{:?}", remove_integration(|| result));
        assert_eq!(code(Ok(())), format!("{:?}", ExitCode::SUCCESS));
        let failed = code(Err(ErrorCode::AccessDenied.into()));
        assert_eq!(failed, format!("{:?}", ExitCode::FAILURE));
    }
}
