//! Files for the tests, only in temporary folders of their own, and an application without
//! windows.

use crate::Shell;
use crate::desktop::{Desktop, NoDesktop, Places};
use crate::registry::tests::Scratch;
use gf_contracts::Event;
use gf_contracts::shell::DriveRemoval;
use gf_runtime::{Builder, EventData, Module, Runtime, Sink, WindowId, WindowTask};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

/// Removed with everything inside at the end of the test.
pub struct Folder(PathBuf);

impl Folder {
    pub fn new(name: &str) -> Self {
        static COUNT: AtomicU32 = AtomicU32::new(0);
        loop {
            let number = COUNT.fetch_add(1, Ordering::Relaxed);
            let name = format!("gf-{name}-{}-{number}", std::process::id());
            let path = crate::items::tests::temp_dir().join(name);
            match std::fs::create_dir(&path) {
                Ok(()) => return Self(path),
                // Left behind by a process that was ended and had the same number.
                Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => (),
                Err(error) => panic!("{}: {error}", path.display()),
            }
        }
    }

    pub fn path(&self) -> &Path {
        &self.0
    }

    pub fn file(&self, name: &str, contents: &[u8]) -> PathBuf {
        let path = self.0.join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, contents).unwrap();
        path
    }

    /// Its path has more than 260 characters.
    pub fn long_file(&self) -> PathBuf {
        let folder = "很长的文件夹名称".repeat(8);
        self.file(
            &[&folder, &folder, &folder, &folder, "a.txt"].join("\\"),
            b"",
        )
    }
}

/// An application without windows and events.
pub struct NoWindow;

impl Sink for NoWindow {
    fn event(&self, _: Option<WindowId>, _: &'static str, _: EventData) {}
    fn frame(&self, _: WindowId, _: Vec<u8>) {}
    fn run(&self, _: WindowId, _: WindowTask) {}
}

/// Wine runs these tests where Windows is not at hand. It lacks some parts of the shell.
pub fn on_wine() -> bool {
    Path::new("C:\\windows\\system32\\winecfg.exe").exists()
}

/// Whether a test that needs Windows itself goes on. Where it does not, it says so past the
/// harness, which hides what successful tests print. The continuous integration always has it.
pub fn windows_only(what: &str) -> bool {
    if on_wine() {
        use std::io::Write;
        let test = std::thread::current();
        let test = test.name().unwrap_or_default();
        let _ = writeln!(
            std::io::stderr(),
            "NOT TESTED without Windows: {what} ({test})"
        );
    }
    !on_wine()
}

/// A link to a folder, for which nobody needs special rights.
pub fn junction(link: &Path, target: &Path) {
    let made = std::process::Command::new("cmd")
        .args(["/c", "mklink", "/J"])
        .args([link, target])
        .output()
        .unwrap();
    assert!(made.status.success(), "{made:?}");
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// An application that has this window, or none.
pub struct TestDesktop {
    window: Option<WindowId>,
    asked: Mutex<Vec<Option<WindowId>>>,
}

impl TestDesktop {
    pub fn with(window: Option<WindowId>) -> Arc<Self> {
        let asked = Mutex::default();
        Arc::new(Self { window, asked })
    }

    /// The windows that were asked for.
    pub fn shown(&self) -> Vec<Option<WindowId>> {
        self.asked.lock().unwrap().clone()
    }
}

impl Desktop for TestDesktop {
    fn show(&self, window: Option<WindowId>) -> Option<WindowId> {
        self.asked.lock().unwrap().push(window);
        self.window
    }
}

/// The commands of this crate. They change nothing outside these places.
pub fn shell(folder: &Folder, keys: &Scratch) -> Shell {
    let places = Places {
        data: folder.path().to_owned(),
        keys: keys.user(),
        program: "D:\\程序 文件\\goodfiles.exe".into(),
        real: false,
    };
    Shell::at(Arc::new(NoDesktop), places)
}

/// The commands of this crate, and where windows accept drops.
pub fn run(folder: &Folder) -> (Runtime, Events, crate::Drops) {
    let events = Events::default();
    let shell = shell(folder, &Scratch::new("run"));
    let drops = shell.drops();
    let runtime = Builder::new().module(shell).build(Arc::new(events.clone()));
    (runtime, events, drops)
}

type Sent = Vec<(&'static str, EventData)>;
type SentTo = Vec<(Option<WindowId>, &'static str, EventData)>;

/// What the interface would get, in its order.
#[derive(Clone, Default)]
pub struct Events(Arc<(Mutex<SentTo>, Condvar)>);

impl Events {
    /// `register` adds what the test needs beside the commands of this crate.
    pub fn runtime(&self, register: impl Fn(&mut Builder) + Send + Sync + 'static) -> Runtime {
        let (folder, keys) = (Folder::new("shell"), Scratch::new("shell"));
        let shell = shell(&folder, &keys);
        self.build(Builder::new().module(shell), move |builder| {
            let _kept = (&folder, &keys);
            register(builder);
        })
    }

    /// Without the commands of this crate.
    pub fn alone(&self, register: impl Fn(&mut Builder) + Send + Sync + 'static) -> Runtime {
        self.build(Builder::new(), register)
    }

    fn build(
        &self,
        builder: Builder,
        register: impl Fn(&mut Builder) + Send + Sync + 'static,
    ) -> Runtime {
        struct Other<F>(F);
        impl<F: Fn(&mut Builder) + Send + Sync + 'static> Module for Other<F> {
            fn name(&self) -> &'static str {
                "test"
            }
            fn register(self: Arc<Self>, builder: &mut Builder) {
                (self.0)(builder);
            }
        }
        builder
            .module(Other(register))
            .build(Arc::new(self.clone()))
    }

    /// With the windows that got them; `None` for all.
    pub fn sent(&self) -> SentTo {
        self.0.0.lock().unwrap().clone()
    }

    /// Only what was said about drives. Changes of the clipboard are told to everybody as well,
    /// also those that other tests make.
    pub fn removals(&self) -> Sent {
        let mut sent = self.all();
        sent.retain(|(name, _)| *name == DriveRemoval::NAME);
        sent
    }

    pub fn all(&self) -> Sent {
        without_windows(&self.0.0.lock().unwrap())
    }

    /// The events of one type.
    pub fn of<E: Event>(&self) -> Vec<E> {
        typed(&self.all())
    }

    /// The first event of a type that `wanted` accepts, which may still have to come.
    pub fn next<E: Event>(&self, wanted: impl Fn(&E) -> bool) -> E {
        let sent = self.wait(|sent| typed(sent).iter().any(&wanted));
        typed(&sent).into_iter().find(wanted).unwrap()
    }

    pub fn forget(&self) {
        self.0.0.lock().unwrap().clear();
    }

    /// Waits until `enough` holds, and fails after ten seconds.
    pub fn wait(&self, enough: impl Fn(&Sent) -> bool) -> Sent {
        let (sent, news) = &*self.0;
        let limit = Duration::from_secs(10);
        let result = news
            .wait_timeout_while(sent.lock().unwrap(), limit, |sent| {
                !enough(&without_windows(sent))
            })
            .unwrap();
        assert!(!result.1.timed_out(), "{:?}", result.0);
        without_windows(&result.0)
    }
}

fn typed<E: Event>(sent: &Sent) -> Vec<E> {
    let sent = sent.iter().filter(|(name, _)| *name == E::NAME);
    sent.map(|(_, data)| serde_json::from_value(data.clone()).unwrap())
        .collect()
}

fn without_windows(sent: &SentTo) -> Sent {
    let sent = sent.iter();
    sent.map(|(_, name, data)| (*name, data.clone())).collect()
}

impl Sink for Events {
    fn event(&self, to: Option<WindowId>, name: &'static str, data: EventData) {
        self.0.0.lock().unwrap().push((to, name, data));
        self.0.1.notify_all();
    }
    fn frame(&self, _: WindowId, _: Vec<u8>) {}
    fn run(&self, _: WindowId, _: WindowTask) {}
}
