//! Puts the modules together and runs the window thread.

use crate::args::Args;
use crate::environment;
use crate::instance;
use crate::outbox::{Outbox, Outgoing};
use crate::prefs::Prefs;
use crate::state::{self, Store};
use crate::webview::Pages;
use crate::window::{self, Start, Windows};
use gf_contracts::app::{
    CheckForUpdate, GetInfo, GetStart, GetUpdateStatus, OpenWindow, PerformWindowAction,
    RecordPerf, SaveSession, SetMaximizeButton, UpdateStatus, WindowAction,
};
use gf_contracts::settings::SettingsChanged;
use gf_contracts::{Empty, ErrorCode};
use gf_runtime::{Builder, Context, Module, data_folder, perf};
use std::process::ExitCode;
use std::sync::Arc;
use std::time::Duration;

pub fn run(args: Args) -> webview2_com::Result<ExitCode> {
    if std::env::var_os(PERF_LOG).is_some() {
        perf::keep();
    }
    perf::mark("app:main");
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
    let windows = Windows::new(start, pages, store.clone(), &name)?;

    // Modules read their data while WebView2 starts; both take most of the time.
    windows.open_first(loaded.saved, args.request)?;
    let runtime = Arc::new(modules(&outbox).build(outbox.clone()));
    perf::mark("app:modules");
    windows.attach(runtime.clone());

    let result = windows.run();
    runtime.stop();
    store.finish(Duration::from_secs(3));
    write_perf_log();
    // In this order, so that the next copy finds the file free.
    drop(reservation);
    drop(instance);
    result.map(|()| ExitCode::SUCCESS)
}

/// Every module of the application. Order matters only for `start` and `stop`.
fn modules(outbox: &Arc<Outbox>) -> Builder {
    Builder::new()
        .module(App {
            outbox: outbox.clone(),
        })
        .module(gf_settings::Settings::new(
            data_folder().join("settings.json"),
        ))
        .module(gf_library::Library::default())
        .module(gf_browse::Browse::default())
        .module(gf_ops::Ops::default())
        .module(gf_search::Search::default())
        .module(gf_media::Media::default())
        .module(gf_shell::Shell::default())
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
