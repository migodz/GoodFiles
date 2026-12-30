//! Settings, kept in one JSON file. Contract: `gf_contracts::settings`.

use gf_contracts::settings::{
    ExportSettings, GetSettings, ImportSettings, ResetSettings, SetSettings, SettingsChanged,
    SettingsMap,
};
use gf_contracts::{Empty, ErrorCode, ErrorInfo};
use gf_runtime::{Builder, Module, Result};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};

pub struct Settings {
    file: PathBuf,
    values: Mutex<SettingsMap>,
}

impl Settings {
    /// Reads the file. A missing or damaged file gives the defaults; a damaged one is kept
    /// beside the new file with the extension `damaged`.
    pub fn open(file: PathBuf) -> Self {
        let values = match std::fs::read(&file) {
            Err(_) => SettingsMap::default(),
            Ok(bytes) => serde_json::from_slice(&bytes).unwrap_or_else(|_| {
                let _ = std::fs::rename(&file, file.with_extension("damaged"));
                SettingsMap::default()
            }),
        };
        Self {
            file,
            values: Mutex::new(values),
        }
    }

    fn lock(&self) -> MutexGuard<'_, SettingsMap> {
        self.values.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Applies a change in memory only after it is stored.
    fn change(&self, edit: impl FnOnce(&mut SettingsMap)) -> Result<()> {
        let mut current = self.lock();
        let mut next = current.clone();
        edit(&mut next);
        write(&self.file, &next)?;
        *current = next;
        Ok(())
    }
}

impl Module for Settings {
    fn name(&self) -> &'static str {
        "settings"
    }

    fn register(self: Arc<Self>, builder: &mut Builder) {
        let this = self.clone();
        builder.command::<GetSettings>(move |_, _| Ok(this.lock().clone()));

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
            write(Path::new(&params.path), &this.lock())?;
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
            Ok(self.lock().clone())
        });
    }
}

/// Replaces the file in one step, so a crash leaves either the old or the new contents.
fn write(file: &Path, values: &SettingsMap) -> Result<()> {
    let text = serde_json::to_vec_pretty(values).map_err(|_| ErrorCode::Internal)?;
    let part = file.with_extension("part");
    let store = || {
        if let Some(folder) = file.parent() {
            std::fs::create_dir_all(folder)?;
        }
        let mut out = std::fs::File::create(&part)?;
        out.write_all(&text)?;
        out.sync_all()?;
        std::fs::rename(&part, file)
    };
    store().map_err(|e| ErrorInfo::from_io(&e).at(file.to_string_lossy()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn values_survive_a_restart_and_damage_falls_back_to_defaults() {
        let folder = std::env::temp_dir().join(format!("gf-settings-{}", std::process::id()));
        let file = folder.join("settings.json");
        let settings = Settings::open(file.clone());
        settings
            .change(|all| {
                all.values.insert("frame.sidebarOpen".into(), json!(false));
            })
            .unwrap();
        let again = Settings::open(file.clone());
        assert_eq!(again.lock().values["frame.sidebarOpen"], json!(false));

        std::fs::write(&file, "{ not json").unwrap();
        assert!(Settings::open(file.clone()).lock().values.is_empty());
        assert!(file.with_extension("damaged").exists());
        std::fs::remove_dir_all(folder).unwrap();
    }
}
