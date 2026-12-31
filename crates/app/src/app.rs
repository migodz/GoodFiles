//! Puts the modules together and runs the window thread.

use crate::args::Args;
use crate::environment;
use crate::outbox::{Outbox, Outgoing};
use crate::state::{self, Store};
use crate::webview::Pages;
use crate::window::{self, Windows};
use gf_contracts::app::{
    CheckForUpdate, GetInfo, GetUpdateStatus, OpenWindow, PerformWindowAction, RecordPerf,
    UpdateStatus, WindowAction,
};
use gf_contracts::{Empty, ErrorCode};
use gf_runtime::{Builder, Module, data_folder, perf};
use std::sync::Arc;
use std::time::Duration;

pub fn run(args: Args) -> webview2_com::Result<()> {
    if std::env::var_os(PERF_LOG).is_some() {
        perf::keep();
    }
    perf::mark("app:main");
    let outbox = Arc::new(Outbox::default());
    let file = data_folder().join("windows.json");
    // One small file, read before there is a window that could wait for it.
    let loaded = state::load(&file);
    let store = Store::new(file, &loaded);
    let pages = Pages::find(args.page);
    let windows = Windows::new(outbox.clone(), pages, store.clone())?;

    // Modules read their data while WebView2 starts; both take most of the time.
    windows.open_first(loaded.saved, args.folder)?;
    let runtime = Arc::new(modules(&outbox).build(outbox.clone()));
    perf::mark("app:modules");
    windows.attach(runtime.clone());

    let result = windows.run();
    runtime.stop();
    store.finish(Duration::from_secs(3));
    write_perf_log();
    result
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

        let outbox = self.outbox.clone();
        builder.command::<OpenWindow>(move |_, params| {
            outbox.push(Outgoing::Do(Box::new(|| {
                window::open_another(params.path.map(Into::into));
            })));
            Ok(Empty {})
        });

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
}
