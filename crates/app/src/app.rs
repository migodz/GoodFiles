//! Puts the modules together and runs the window thread.

use crate::args::Args;
use crate::environment;
use crate::outbox::{Outbox, Outgoing};
use crate::update::{Host, Updates};
use crate::webview::Pages;
use crate::window::Windows;
use gf_contracts::Empty;
use gf_contracts::app::{GetInfo, OpenWindow, PerformWindowAction, RecordPerf, WindowAction};
use gf_runtime::{Builder, Module, data_folder, perf};
use std::sync::{Arc, mpsc};

pub fn run(args: Args) -> webview2_com::Result<()> {
    if std::env::var_os(PERF_LOG).is_some() {
        perf::keep();
    }
    perf::mark("app:main");
    let outbox = Arc::new(Outbox::default());
    let windows = Windows::new(outbox.clone(), Pages::find(args.page))?;

    // Modules read their data while WebView2 starts; both take most of the time.
    windows.open(args.folder.as_deref())?;
    let runtime = Arc::new(modules(&outbox).build(outbox.clone()));
    perf::mark("app:modules");
    windows.attach(runtime.clone());

    let result = windows.run();
    runtime.stop();
    write_perf_log();
    result
}

/// Every module of the application. Order matters only for `start` and `stop`.
fn modules(outbox: &Arc<Outbox>) -> Builder {
    let updates = Updates::new(Running {
        outbox: outbox.clone(),
    });
    Builder::new()
        .module(App {
            outbox: outbox.clone(),
            updates: updates.clone(),
        })
        .module(updates)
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

/// For the update that wants to end the application.
struct Running {
    outbox: Arc<Outbox>,
}

impl Host for Running {
    /// This build has no file operations yet.
    fn is_busy(&self) -> bool {
        false
    }

    fn quit(&self) -> bool {
        let (done, result) = mpsc::sync_channel(1);
        self.outbox.push(Outgoing::Do(Box::new(move || {
            crate::window::quit();
            let _ = done.send(true);
        })));
        result.recv().unwrap_or(false)
    }
}

/// Windows and version.
struct App {
    outbox: Arc<Outbox>,
    updates: Updates,
}

impl Module for App {
    fn name(&self) -> &'static str {
        "app"
    }

    fn register(self: Arc<Self>, builder: &mut Builder) {
        builder.command::<GetInfo>(|_, _| Ok(environment::info()));

        let updates = self.updates.clone();
        builder.command::<PerformWindowAction>(move |context, params| {
            let is_ready = params.action == WindowAction::Ready;
            if is_ready {
                perf::mark("app:ready");
            }
            context.on_window_thread(move |window| crate::window::act(window, params.action))?;
            if is_ready {
                updates.begin(context);
            }
            Ok(Empty {})
        });

        builder.command::<OpenWindow>(move |_, params| {
            self.outbox.push(Outgoing::Do(Box::new(move || {
                crate::window::open_another(params.path.as_deref());
            })));
            Ok(Empty {})
        });

        builder.command::<RecordPerf>(|context, params| {
            if !perf::kept() {
                return Ok(Empty {});
            }
            let start = context.on_window_thread(crate::window::page_start_ms)?;
            for mut mark in params.marks {
                mark.at_ms += start;
                perf::record(mark);
            }
            Ok(Empty {})
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gf_contracts::app::WindowActionParams;
    use gf_runtime::{EventData, Sink, WindowId, WindowTask};

    struct Page;

    impl Sink for Page {
        fn event(&self, _to: Option<WindowId>, _name: &'static str, _data: EventData) {}
        fn frame(&self, _to: WindowId, _bytes: Vec<u8>) {}
        fn run(&self, _on: WindowId, task: WindowTask) {
            task(0);
        }
    }

    #[test]
    fn updates_begin_after_the_first_drawing() {
        let outbox = Arc::new(Outbox::default());
        let updates = Updates::new(Running {
            outbox: outbox.clone(),
        });
        let app = App {
            outbox,
            updates: updates.clone(),
        };
        let runtime = Builder::new().module(app).build(Arc::new(Page));
        let act = |action| {
            let params = WindowActionParams { action };
            let context = runtime.context();
            context.call::<PerformWindowAction>(params).unwrap();
        };
        act(WindowAction::Minimize);
        assert!(!updates.has_begun());
        act(WindowAction::Ready);
        assert!(updates.has_begun());
    }

    #[test]
    fn the_window_thread_ends_the_application_for_an_update() {
        let outbox = Arc::new(Outbox::default());
        let running = Running {
            outbox: outbox.clone(),
        };
        let request = std::thread::spawn(move || running.quit());
        let task = std::iter::repeat_with(|| outbox.next()).flatten().next();
        assert!(!request.is_finished());
        let Some(Outgoing::Do(task)) = task else {
            panic!("nothing for the window thread");
        };
        task();
        assert!(request.join().unwrap());
    }
}
