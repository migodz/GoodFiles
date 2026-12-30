//! Settings, kept in one JSON file. Contract: `gf_contracts::settings`.

use gf_contracts::settings::{
    ExportSettings, GetSettings, ImportSettings, ResetSettings, SetSettings, SettingsChanged,
    SettingsMap,
};
use gf_contracts::{Empty, ErrorCode, ErrorInfo};
use gf_runtime::{Builder, Module, Result};
use std::io::{ErrorKind, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};

pub struct Settings {
    file: PathBuf,
    /// `None` until the file was read. While it cannot be read, nothing is written either, so
    /// that stored values are never replaced by defaults.
    values: Mutex<Option<SettingsMap>>,
}

impl Settings {
    /// The file is read on first use, which happens on a worker thread.
    pub fn new(file: PathBuf) -> Self {
        Self {
            file,
            values: Mutex::new(None),
        }
    }

    /// Runs `work` with the stored values.
    fn with<T>(&self, work: impl FnOnce(&mut SettingsMap) -> Result<T>) -> Result<T> {
        let mut values = self.values.lock().unwrap_or_else(|e| e.into_inner());
        if values.is_none() {
            *values = Some(read(&self.file)?);
        }
        work(values.get_or_insert_default())
    }

    /// Applies a change in memory only after it is stored.
    fn change(&self, edit: impl FnOnce(&mut SettingsMap)) -> Result<()> {
        self.with(|current| {
            let mut next = current.clone();
            edit(&mut next);
            write(&self.file, &next)?;
            *current = next;
            Ok(())
        })
    }
}

impl Module for Settings {
    fn name(&self) -> &'static str {
        "settings"
    }

    fn register(self: Arc<Self>, builder: &mut Builder) {
        let this = self.clone();
        builder.command::<GetSettings>(move |_, _| {
            // The application can start with defaults; saving reports what is wrong.
            Ok(this.with(|all| Ok(all.clone())).unwrap_or_default())
        });

        let this = self.clone();
        builder.command::<SetSettings>(move |context, params| {
            this.change(|all| all.values.extend(params.values.clone()))?;
            context.emit(SettingsChanged {
                values: params.values,
                reset: vec![],
            });
            Ok(Empty {})
        });

        let this = self.clone();
        builder.command::<ResetSettings>(move |context, params| {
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
        });

        let this = self.clone();
        builder.command::<ExportSettings>(move |_, params| {
            this.with(|all| write(Path::new(&params.path), all))?;
            Ok(Empty {})
        });

        builder.command::<ImportSettings>(move |context, params| {
            let bytes =
                std::fs::read(&params.path).map_err(|e| ErrorInfo::from_io(&e).at(&params.path))?;
            let imported: SettingsMap = serde_json::from_slice(&bytes)
                .map_err(|_| ErrorInfo::new(ErrorCode::Corrupt).at(&params.path))?;
            self.change(|all| all.values.extend(imported.values.clone()))?;
            context.emit(SettingsChanged {
                values: imported.values,
                reset: vec![],
            });
            self.with(|all| Ok(all.clone()))
        });
    }
}

/// A missing file gives the defaults. A damaged one does too, and is kept beside the new file
/// with the extension `damaged`.
fn read(file: &Path) -> Result<SettingsMap> {
    let bytes = match std::fs::read(file) {
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(SettingsMap::default()),
        result => result.map_err(|e| failed(&e, file))?,
    };
    serde_json::from_slice(&bytes).or_else(|_| {
        std::fs::rename(file, file.with_extension("damaged")).map_err(|e| failed(&e, file))?;
        Ok(SettingsMap::default())
    })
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
    use serde_json::json;

    fn folder(name: &str) -> PathBuf {
        let folder =
            std::env::temp_dir().join(format!("gf-settings-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        folder
    }

    fn set(settings: &Settings, key: &str) -> Result<()> {
        settings.change(|all| {
            all.values.insert(key.into(), json!(false));
        })
    }

    fn keys(file: &Path) -> Vec<String> {
        let settings = Settings::new(file.to_owned());
        settings
            .with(|all| Ok(all.values.keys().cloned().collect()))
            .unwrap()
    }

    #[test]
    fn values_survive_a_restart_and_damage_falls_back_to_defaults() {
        let folder = folder("restart");
        let file = folder.join("settings.json");
        set(&Settings::new(file.clone()), "frame.sidebarOpen").unwrap();
        assert_eq!(keys(&file), ["frame.sidebarOpen"]);

        std::fs::write(&file, "{ not json").unwrap();
        assert!(keys(&file).is_empty());
        assert!(file.with_extension("damaged").exists());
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
    fn storing_leaves_other_files_alone() {
        let folder = folder("export");
        std::fs::write(folder.join("backup.part"), "mine").unwrap();
        write(&folder.join("backup.json"), &SettingsMap::default()).unwrap();
        assert_eq!(std::fs::read(folder.join("backup.part")).unwrap(), b"mine");
        assert_eq!(std::fs::read_dir(&folder).unwrap().count(), 2);
        std::fs::remove_dir_all(folder).unwrap();
    }
}
