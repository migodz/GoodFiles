//! Settings, kept in one JSON file. Contract: `gf_contracts::settings`.

use gf_contracts::settings::{
    ExportSettings, GetSettings, ImportSettings, NOT_IN_FILES, ResetSettings, SetSettings,
    SettingsChanged, SettingsMap,
};
use gf_contracts::{Empty, ErrorCode, ErrorInfo};
use gf_runtime::{Builder, Module, Result};
use std::fs::{File, OpenOptions, TryLockError};
use std::io::{ErrorKind, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// Every request reads the file, which is small. No copy is kept, because another process of
/// the application may have changed it.
pub struct Settings {
    file: PathBuf,
    /// Held by a change from its start to its end.
    changing: Mutex<()>,
    /// The process ends: nothing waits for other processes any more.
    stopping: AtomicBool,
    patience: Duration,
}

/// How long a change waits for another process. A slow drive needs a fraction of it for one
/// change; a process that takes longer hangs.
const PATIENCE: Duration = Duration::from_secs(5);

/// How long reading waits, so that it usually sees a change that is just being written. The
/// first window appears only after it.
const READING_PATIENCE: Duration = Duration::from_millis(200);

/// Lane of all requests: a value that was set is what the next request reads.
const LANE: &str = "settings";

impl Settings {
    pub fn new(file: PathBuf) -> Self {
        Self {
            file,
            changing: Mutex::default(),
            stopping: AtomicBool::new(false),
            patience: PATIENCE,
        }
    }

    /// For the host itself. `settings.get` answers with the defaults when the file cannot be read
    /// or is damaged; this fails, so that nothing is recorded or deleted because of a default
    /// that the user may have changed. Works beside the module, on a value of its own.
    pub fn stored(&self) -> Result<SettingsMap> {
        // As in `values`.
        let _others = self.lock(READING_PATIENCE);
        load(&self.file)?
            .map_err(|_| ErrorInfo::new(ErrorCode::Corrupt).at(self.file.to_string_lossy()))
    }

    fn values(&self) -> Result<SettingsMap> {
        // The file is always complete, so it can be read beside a process that hangs.
        let _others = self.lock(READING_PATIENCE);
        read(&self.file)
    }

    /// While the file cannot be read or another process keeps it, nothing is written either, so
    /// that stored values are never replaced by defaults and no change is lost.
    fn change(&self, edit: impl FnOnce(&mut SettingsMap)) -> Result<()> {
        let _own = self.changing.lock().unwrap_or_else(|e| e.into_inner());
        let _others = self.lock(self.patience)?;
        let mut values = read(&self.file)?;
        edit(&mut values);
        write(&self.file, &values)
    }

    /// Keeps other processes and threads away from the file until the result is dropped, and
    /// fails with `InUse` when one of them does not let go of it. `None` where there can be no
    /// lock, as on some network drives: a change still replaces the file as a whole there, and
    /// only a change made at the same moment could be lost.
    fn lock(&self, patience: Duration) -> Result<Option<File>> {
        let start = Instant::now();
        loop {
            match try_lock(&self.file) {
                Ok(lock) => return Ok(Some(lock)),
                Err(TryLockError::Error(error))
                    if ErrorInfo::from_io(&error).code != ErrorCode::InUse =>
                {
                    return Ok(None);
                }
                Err(_) if self.stopping.load(Ordering::Relaxed) || start.elapsed() >= patience => {
                    return Err(ErrorInfo::new(ErrorCode::InUse).at(self.file.to_string_lossy()));
                }
                Err(_) => std::thread::sleep(Duration::from_millis(5)),
            }
        }
    }
}

fn try_lock(file: &Path) -> std::result::Result<File, TryLockError> {
    if let Some(folder) = file.parent() {
        std::fs::create_dir_all(folder).map_err(TryLockError::Error)?;
    }
    let lock = OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(file.with_extension("lock"))
        .map_err(TryLockError::Error)?;
    lock.try_lock()?;
    Ok(lock)
}

impl Module for Settings {
    fn name(&self) -> &'static str {
        "settings"
    }

    fn register(self: Arc<Self>, builder: &mut Builder) {
        let this = self.clone();
        builder.ordered::<GetSettings>(
            LANE,
            |_| 0,
            move |_, _| {
                // The application can start with defaults; saving reports what is wrong.
                Ok(this.values().unwrap_or_default())
            },
        );

        let this = self.clone();
        builder.ordered::<SetSettings>(
            LANE,
            |_| 0,
            move |context, params| {
                this.change(|all| all.values.extend(params.values.clone()))?;
                context.emit(SettingsChanged {
                    values: params.values,
                    reset: vec![],
                });
                Ok(Empty {})
            },
        );

        let this = self.clone();
        builder.ordered::<ResetSettings>(
            LANE,
            |_| 0,
            move |context, params| {
                let mut reset = params.keys;
                this.change(|all| {
                    if reset.is_empty() {
                        reset = all.values.keys().cloned().collect();
                    }
                    all.values.retain(|key, _| !reset.contains(key));
                })?;
                context.emit(SettingsChanged {
                    values: Default::default(),
                    reset,
                });
                Ok(Empty {})
            },
        );

        let this = self.clone();
        builder.ordered::<ExportSettings>(
            LANE,
            |_| 0,
            move |_, params| {
                let path = Path::new(&params.path);
                // The settings would lose what is left out.
                if is_same(path, &this.file) {
                    return Err(ErrorInfo::new(ErrorCode::InvalidRequest).at(&params.path));
                }
                write(path, &for_files(this.values()?))?;
                Ok(Empty {})
            },
        );

        builder.ordered::<ImportSettings>(
            LANE,
            |_| 0,
            move |context, params| {
                let bytes = std::fs::read(&params.path)
                    .map_err(|e| ErrorInfo::from_io(&e).at(&params.path))?;
                let imported: SettingsMap = serde_json::from_slice(&bytes)
                    .map_err(|_| ErrorInfo::new(ErrorCode::Corrupt).at(&params.path))?;
                let imported = for_files(imported);
                self.change(|all| all.values.extend(imported.values.clone()))?;
                context.emit(SettingsChanged {
                    values: imported.values.clone(),
                    reset: vec![],
                });
                Ok(imported)
            },
        );
    }

    fn stop(&self) {
        self.stopping.store(true, Ordering::Relaxed);
        // A change that is being written holds this.
        drop(self.changing.lock());
    }
}

/// What may be in a file that the user keeps or gets from elsewhere.
fn for_files(mut settings: SettingsMap) -> SettingsMap {
    settings
        .values
        .retain(|key, _| !NOT_IN_FILES.contains(&key.as_str()));
    settings
}

fn is_same(a: &Path, b: &Path) -> bool {
    let real = |path: &Path| path.canonicalize().unwrap_or_else(|_| path.to_owned());
    real(a) == real(b)
}

/// A missing file gives the defaults. A damaged one does too; a copy of it is kept with the
/// extension `damaged`. The file itself stays until a change replaces it, because another
/// process may have written it anew in the meantime.
fn read(file: &Path) -> Result<SettingsMap> {
    load(file)?.or_else(|damaged| {
        std::fs::write(file.with_extension("damaged"), damaged).map_err(|e| failed(&e, file))?;
        Ok(SettingsMap::default())
    })
}

/// The inner error has the contents of a damaged file.
fn load(file: &Path) -> Result<std::result::Result<SettingsMap, Vec<u8>>> {
    match std::fs::read(file) {
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(Ok(SettingsMap::default())),
        Err(error) => Err(failed(&error, file)),
        Ok(bytes) => Ok(serde_json::from_slice(&bytes).map_err(|_| bytes)),
    }
}

/// Replaces the file in one step, so a crash leaves either the old or the new contents.
fn write(file: &Path, values: &SettingsMap) -> Result<()> {
    static LAST: AtomicU32 = AtomicU32::new(0);
    let text = serde_json::to_vec_pretty(values).map_err(|_| ErrorCode::Internal)?;
    let part = file.with_extension(format!(
        "{}-{}.part",
        std::process::id(),
        LAST.fetch_add(1, Ordering::Relaxed)
    ));
    let store = || {
        if let Some(folder) = file.parent() {
            std::fs::create_dir_all(folder)?;
        }
        // Fails instead of replacing a file that has this name by chance.
        let mut out = std::fs::File::create_new(&part)?;
        out.write_all(&text)
            .and_then(|()| out.sync_all())
            .and_then(|()| std::fs::rename(&part, file))
            .inspect_err(|_| {
                let _ = std::fs::remove_file(&part);
            })
    };
    store().map_err(|e| failed(&e, file))
}

fn failed(error: &std::io::Error, file: &Path) -> ErrorInfo {
    ErrorInfo::from_io(error).at(file.to_string_lossy())
}

#[cfg(test)]
mod tests {
    use super::*;
    use gf_contracts::Event;
    use gf_contracts::settings::{NOT_IN_FILES, SettingsFile, SettingsKeys};
    use gf_runtime::{EventData, Runtime, Sink, WindowId, WindowTask};
    use serde_json::json;
    use std::hash::BuildHasher;

    /// Makes a new folder. Its name is not used again: numbers of processes are, and a test that
    /// was ended leaves its folder behind.
    fn folder(name: &str) -> PathBuf {
        let random = std::hash::RandomState::new().hash_one(name);
        let folder = std::env::temp_dir().join(format!("gf-settings-{name}-{random:016x}"));
        std::fs::create_dir(&folder).unwrap();
        folder
    }

    /// Keeps what was announced, each with what the file had at that moment.
    struct Announced {
        file: PathBuf,
        all: Mutex<Vec<(EventData, SettingsMap)>>,
    }

    impl Sink for Announced {
        fn event(&self, _: Option<WindowId>, name: &'static str, data: EventData) {
            assert_eq!(name, SettingsChanged::NAME);
            let stored = read(&self.file).unwrap();
            self.all.lock().unwrap().push((data, stored));
        }
        fn frame(&self, _: WindowId, _: Vec<u8>) {}
        fn run(&self, _: WindowId, _: WindowTask) {}
    }

    fn start(file: &Path) -> (Runtime, Arc<Announced>) {
        let announced = Arc::new(Announced {
            file: file.to_owned(),
            all: Mutex::default(),
        });
        let settings = Settings::new(file.to_owned());
        let runtime = Builder::new().module(settings).build(announced.clone());
        (runtime, announced)
    }

    fn file_param(path: &Path) -> SettingsFile {
        SettingsFile {
            path: path.to_str().unwrap().into(),
        }
    }

    fn store(file: &Path, values: &serde_json::Value) {
        std::fs::write(file, json!({ "values": values }).to_string()).unwrap();
    }

    fn stored(file: &Path) -> serde_json::Value {
        json!(read(file).unwrap().values)
    }

    fn set(settings: &Settings, key: &str) -> Result<()> {
        settings.change(|all| {
            all.values.insert(key.into(), json!(false));
        })
    }

    fn keys(file: &Path) -> Vec<String> {
        let all = Settings::new(file.to_owned()).values().unwrap();
        all.values.keys().cloned().collect()
    }

    #[test]
    fn values_survive_a_restart_and_damage_falls_back_to_defaults() {
        let folder = folder("restart");
        let file = folder.join("settings.json");
        set(&Settings::new(file.clone()), "frame.sidebarOpen").unwrap();
        assert_eq!(keys(&file), ["frame.sidebarOpen"]);

        std::fs::write(&file, "{ not json").unwrap();
        assert!(keys(&file).is_empty());
        let kept = std::fs::read(file.with_extension("damaged")).unwrap();
        assert_eq!(kept, b"{ not json");
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn a_file_that_cannot_be_read_is_never_replaced() {
        let folder = folder("unreadable");
        let file = folder.join("settings.json");
        // A folder in its place fails to read for every user, also for administrators.
        std::fs::create_dir(&file).unwrap();
        let settings = Settings::new(file.clone());
        assert!(set(&settings, "a.b").is_err());
        assert!(file.is_dir());

        // Read again as soon as it is possible.
        std::fs::remove_dir(&file).unwrap();
        set(&Settings::new(file.clone()), "first").unwrap();
        set(&settings, "second").unwrap();
        assert_eq!(keys(&file), ["first", "second"]);

        // A damaged file that cannot be set aside stays as it is.
        std::fs::write(&file, "{ not json").unwrap();
        std::fs::create_dir_all(file.with_extension("damaged").join("in the way")).unwrap();
        assert!(set(&Settings::new(file.clone()), "a.b").is_err());
        assert_eq!(std::fs::read(&file).unwrap(), b"{ not json");
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn two_processes_keep_each_others_changes() {
        let folder = folder("processes");
        let file = folder.join("settings.json");
        // Locks belong to the opened file, so two of these act like two processes.
        let both = [(); 2].map(|()| Settings::new(file.clone()));
        std::thread::scope(|scope| {
            for (name, settings) in ["a", "b"].iter().zip(&both) {
                scope.spawn(move || {
                    for i in 10..40 {
                        set(settings, &format!("{name}.{i}")).unwrap();
                    }
                });
            }
        });
        assert_eq!(keys(&file).len(), 60);
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn a_change_waits_for_a_slow_one_of_another_process() {
        let folder = folder("slow");
        let file = folder.join("settings.json");
        let (slow, other) = (Settings::new(file.clone()), Settings::new(file.clone()));
        let (started, writing) = std::sync::mpsc::channel();
        std::thread::scope(|scope| {
            scope.spawn(|| {
                slow.change(|all| {
                    started.send(()).unwrap();
                    std::thread::sleep(Duration::from_millis(900));
                    all.values.insert("slow".into(), json!(1));
                })
                .unwrap();
            });
            writing.recv().unwrap();
            set(&other, "other").unwrap();
        });
        assert_eq!(keys(&file), ["other", "slow"]);
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn nothing_is_written_while_another_process_hangs() {
        let folder = folder("hangs");
        let file = folder.join("settings.json");
        let mut settings = Settings::new(file.clone());
        settings.patience = Duration::from_millis(50);
        set(&settings, "first").unwrap();

        let hanging = lock_of_another_process(&file);
        let error = set(&settings, "second").unwrap_err();
        assert_eq!(error.code, ErrorCode::InUse);
        assert_eq!(settings.values().unwrap().values.len(), 1);

        drop(hanging);
        set(&settings, "second").unwrap();
        assert_eq!(keys(&file), ["first", "second"]);
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn stopping_waits_for_a_change_that_is_being_written() {
        let folder = folder("stop");
        let file = folder.join("settings.json");
        let settings = Settings::new(file.clone());
        let (started, writing) = std::sync::mpsc::channel();
        std::thread::scope(|scope| {
            scope.spawn(|| {
                settings
                    .change(|all| {
                        started.send(()).unwrap();
                        std::thread::sleep(Duration::from_millis(50));
                        all.values.insert("a".into(), json!(1));
                    })
                    .unwrap();
            });
            writing.recv().unwrap();
            settings.stop();
            assert_eq!(keys(&file), ["a"]);
        });
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn storing_leaves_other_files_alone() {
        let folder = folder("export");
        std::fs::write(folder.join("backup.part"), "mine").unwrap();
        write(&folder.join("backup.json"), &SettingsMap::default()).unwrap();
        assert_eq!(std::fs::read(folder.join("backup.part")).unwrap(), b"mine");
        assert_eq!(std::fs::read_dir(&folder).unwrap().count(), 2);
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn a_process_that_hangs_delays_neither_reading_nor_the_end() {
        let folder = folder("prompt");
        let file = folder.join("settings.json");
        let settings = Settings::new(file.clone());
        set(&settings, "first").unwrap();
        let hanging = lock_of_another_process(&file);

        std::thread::scope(|scope| {
            let change = scope.spawn(|| set(&settings, "second"));
            std::thread::sleep(Duration::from_millis(50));

            // Also while a change of this process waits.
            let start = Instant::now();
            assert_eq!(settings.values().unwrap().values.len(), 1);
            assert!(start.elapsed() < Duration::from_secs(1));

            let start = Instant::now();
            settings.stop();
            assert!(start.elapsed() < Duration::from_secs(1));
            assert_eq!(change.join().unwrap().unwrap_err().code, ErrorCode::InUse);
        });
        drop(hanging);
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn reading_a_damaged_file_leaves_it_to_the_process_that_replaces_it() {
        let folder = folder("damaged");
        let file = folder.join("settings.json");
        std::fs::write(&file, "{ not json").unwrap();
        // Another process is about to write the settings anew.
        let writing = lock_of_another_process(&file);
        let mut settings = Settings::new(file.clone());
        settings.patience = Duration::ZERO;
        assert!(settings.values().unwrap().values.is_empty());
        assert_eq!(std::fs::read(&file).unwrap(), b"{ not json");
        drop(writing);
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn an_exported_file_has_no_permissions() {
        let folder = folder("no-permissions");
        let (file, backup) = (folder.join("settings.json"), folder.join("backup.json"));
        let mut values = json!({ "settings.theme": "dark" });
        for key in NOT_IN_FILES {
            values[key] = json!(1);
        }
        store(&file, &values);

        let (runtime, _) = start(&file);
        let context = runtime.context();
        context.call::<ExportSettings>(file_param(&backup)).unwrap();
        assert_eq!(stored(&backup), json!({ "settings.theme": "dark" }));
        assert_eq!(stored(&file), values);
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn an_exported_file_never_replaces_the_settings() {
        let folder = folder("own-file");
        let file = folder.join("settings.json");
        let values = json!({ "settings.historyDays": 365 });
        store(&file, &values);

        let (runtime, _) = start(&file);
        std::fs::create_dir(folder.join("other")).unwrap();
        let same = folder.join("other").join("..").join("settings.json");
        let error = runtime.context().call::<ExportSettings>(file_param(&same));
        assert_eq!(error.unwrap_err().code, ErrorCode::InvalidRequest);
        assert_eq!(stored(&file), values);
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn an_imported_file_brings_no_permissions_back() {
        let folder = folder("old-permissions");
        let (file, backup) = (folder.join("settings.json"), folder.join("backup.json"));
        store(
            &file,
            &json!({ "ai.enabled": false, "settings.historyDays": 365, "settings.theme": "light" }),
        );
        let mut old = json!({ "settings.theme": "dark", "later.unknown": [1] });
        for key in NOT_IN_FILES {
            old[key] = json!(true);
        }
        store(&backup, &old);

        let (runtime, announced) = start(&file);
        let context = runtime.context();
        let answer = context.call::<ImportSettings>(file_param(&backup)).unwrap();
        let taken = json!({ "settings.theme": "dark", "later.unknown": [1] });
        assert_eq!(json!(answer.values), taken);

        let all = json!({
            "ai.enabled": false,
            "later.unknown": [1],
            "settings.historyDays": 365,
            "settings.theme": "dark",
        });
        let announced = std::mem::take(&mut *announced.all.lock().unwrap());
        let [(event, stored_then)] = announced.as_slice() else {
            panic!("announced {} times", announced.len());
        };
        assert_eq!(*event, json!({ "values": taken, "reset": [] }));
        assert_eq!(json!(stored_then.values), all);
        assert_eq!(stored(&file), all);
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn a_reset_concerns_the_named_settings_and_without_names_all() {
        let folder = folder("reset");
        let file = folder.join("settings.json");
        let theme = "settings.theme".to_owned();
        store(
            &file,
            &json!({ "settings.historyDays": 365, "settings.theme": "dark" }),
        );
        let (runtime, announced) = start(&file);
        let reset = |keys| {
            runtime
                .context()
                .call::<ResetSettings>(SettingsKeys { keys })
        };

        reset(vec![theme]).unwrap();
        assert_eq!(stored(&file), json!({ "settings.historyDays": 365 }));
        reset(vec![]).unwrap();
        assert_eq!(stored(&file), json!({}));
        let announced = announced.all.lock().unwrap();
        let reset = announced.iter().map(|(event, _)| &event["reset"]);
        assert!(reset.eq([&json!(["settings.theme"]), &json!(["settings.historyDays"])]));
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn the_host_can_tell_defaults_from_settings_that_cannot_be_read() {
        let folder = folder("known");
        let file = folder.join("settings.json");
        let settings = Settings::new(file.clone());
        let (runtime, _) = start(&file);
        let get = || runtime.context().call::<GetSettings>(Empty {}).unwrap();
        assert!(settings.stored().unwrap().values.is_empty());

        store(&file, &json!({ "settings.keepRecent": false }));
        assert_eq!(settings.stored().unwrap().values, get().values);

        std::fs::write(&file, "{ not json").unwrap();
        assert_eq!(settings.stored().unwrap_err().code, ErrorCode::Corrupt);
        assert!(get().values.is_empty());

        // A folder in its place fails to read for every user, also for administrators.
        std::fs::remove_file(&file).unwrap();
        std::fs::create_dir(&file).unwrap();
        assert!(settings.stored().is_err());
        assert!(get().values.is_empty());
        std::fs::remove_dir_all(folder).unwrap();
    }

    /// Virus scanners and backups open files this way for a moment.
    #[cfg(windows)]
    #[test]
    fn a_lock_file_that_a_program_keeps_for_itself_is_waited_for() {
        use std::os::windows::fs::OpenOptionsExt;
        let folder = folder("exclusive");
        let file = folder.join("settings.json");
        let mut settings = Settings::new(file.clone());
        set(&settings, "first").unwrap();
        let open = || {
            let mut alone = OpenOptions::new();
            alone.read(true).share_mode(0);
            alone.open(file.with_extension("lock")).unwrap()
        };

        settings.patience = Duration::from_millis(50);
        let kept = open();
        let error = set(&settings, "second").unwrap_err();
        assert_eq!(error.code, ErrorCode::InUse);
        assert_eq!(keys(&file), ["first"]);
        drop(kept);

        settings.patience = PATIENCE;
        let kept = open();
        std::thread::scope(|scope| {
            let change = scope.spawn(|| set(&settings, "second"));
            std::thread::sleep(Duration::from_millis(100));
            drop(kept);
            change.join().unwrap().unwrap();
        });
        assert_eq!(keys(&file), ["first", "second"]);
        std::fs::remove_dir_all(folder).unwrap();
    }

    fn lock_of_another_process(file: &Path) -> File {
        let lock = File::create(file.with_extension("lock")).unwrap();
        lock.try_lock().unwrap();
        lock
    }
}
