use super::{Staging, Transfers, count_one, split};
use crate::clipboard::{self, Content};
use crate::disk::{Facts, ItemKind};
use crate::effects::{Effect, Stamp};
use crate::names;
use crate::paths::{failed, shown};
use crate::shortcut;
use crate::transfer::{Entry, Names, Phase};
use crate::work::{Tools, Work, take_chosen};
use gf_contracts::ops::Resolution;
use gf_contracts::{ErrorCode, ErrorInfo};
use gf_runtime::Result;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

/// Creates a folder and moves or copies items into it.
pub struct CreateFolder {
    path: PathBuf,
    done: bool,
    items: Transfers,
}

impl CreateFolder {
    pub fn new(parent: &Path, name: &str, items: Vec<PathBuf>, copy: bool) -> Result<Self> {
        names::check(name)?;
        let path = parent.join(name);
        Ok(Self {
            items: if copy {
                Transfers::copy(items, &path, false)?
            } else {
                Transfers::relocate(items, &path, false)?
            },
            path,
            done: false,
        })
    }
}

impl Work for CreateFolder {
    fn run(&mut self, tools: &Tools<'_>) -> Result<Vec<ErrorInfo>> {
        if !self.done {
            tools.watch.total(1, 0);
            let created = create_folder(tools, &self.path);
            tools.control.finished_item();
            match created {
                Ok(()) => self.done = true,
                Err(error) if error.code == ErrorCode::Cancelled => return Err(error),
                Err(error) => return Ok(vec![error]),
            }
        }
        self.items.run(tools)
    }

    fn split(&mut self, chosen: &[usize]) -> Option<Box<dyn Work>> {
        // The folder is there as soon as an item has failed.
        self.items.split(chosen)
    }
}

/// Creates and records an empty folder.
pub(super) fn create_folder(tools: &Tools<'_>, path: &Path) -> Result<()> {
    tools.control.check()?;
    let empty = Facts {
        kind: ItemKind::Folder,
        size: 0,
        modified: 0,
        created: 0,
        attributes: 0,
        id: None,
    };
    let effect = Effect::Created {
        path: path.to_owned(),
        source: None,
        stamp: Stamp::of(Path::new(""), &empty),
    };
    let ids = tools.recorder.announce(&[(effect.clone(), None)])?;
    let created = tools.disk.create_folder(path, None);
    let created = created.map_err(|e| failed(&e, path));
    let done = created.is_ok().then_some(effect);
    let settled = ids.into_iter().map(|id| (id, done.clone()));
    // What is not settled is found out by the recovery.
    let _ = tools.recorder.settle(&settled.collect::<Vec<_>>());
    created?;
    tools.watch.created(path);
    Ok(())
}

/// Creates an empty file, or a copy of a template.
pub struct CreateFile {
    path: PathBuf,
    template: Option<PathBuf>,
}

impl CreateFile {
    pub fn new(parent: &Path, name: &str, template: Option<PathBuf>) -> Result<Self> {
        names::check(name)?;
        Ok(Self {
            path: parent.join(name),
            template,
        })
    }

    fn create(&self, tools: &Tools<'_>) -> Result<()> {
        if tools.disk.facts(&self.path).is_ok() {
            return Err(ErrorInfo::new(ErrorCode::AlreadyExists).at(shown(&self.path)));
        }
        let staging = Staging::new(tools, folder_of(&self.path))?;
        let prepared = staging.path.join("file");
        match &self.template {
            Some(template) => {
                self.fill(tools, template, &prepared)?;
            }
            None => shortcut::write_new(&prepared, b"")?,
        }
        staging.place_new(prepared, &self.path)
    }
}

impl CreateFile {
    /// The document is new, not its template: it can be changed, and gets the present date.
    fn fill(&self, tools: &Tools<'_>, template: &Path, new: &Path) -> Result<()> {
        const READ_ONLY: u32 = 0x1;
        let disk = tools.disk;
        let unread = |e: std::io::Error| failed(&e, template);
        let mut facts = disk.facts(template).map_err(unread)?;
        let mut source = template.to_owned();
        if let ItemKind::Link { .. } = facts.kind {
            // Changing a copy of the link would change the template.
            source = std::fs::canonicalize(template).map_err(unread)?;
            facts = disk.facts(&source).map_err(unread)?;
        }
        if facts.kind != ItemKind::File {
            return Err(ErrorInfo::new(ErrorCode::InvalidRequest).at(shown(template)));
        }
        let copied = disk.copy(&source, new, &mut |_| tools.control.check());
        copied.map_err(|error| {
            if error.path == Some(shown(&source)) {
                error.at(shown(template))
            } else {
                error
            }
        })?;
        let unwritten = |e: std::io::Error| failed(&e, &self.path);
        if facts.attributes & READ_ONLY != 0 {
            let attributes = facts.attributes & !READ_ONLY;
            disk.set_attributes(new, attributes).map_err(unwritten)?;
        }
        let file = std::fs::File::options().write(true).open(new);
        file.and_then(|file| file.set_modified(SystemTime::now()))
            .map_err(unwritten)?;
        disk.flush(&[new]).map_err(unwritten)
    }
}

impl Work for CreateFile {
    fn run(&mut self, tools: &Tools<'_>) -> Result<Vec<ErrorInfo>> {
        match self.create(tools) {
            Ok(()) => Ok(vec![]),
            Err(error) if error.code == ErrorCode::Cancelled => Err(error),
            Err(error) => Ok(vec![ErrorInfo {
                path: Some(shown(self.template_or_path(&error))),
                ..error
            }]),
        }
    }
}

impl CreateFile {
    /// The file that an error is about.
    fn template_or_path(&self, error: &ErrorInfo) -> &Path {
        let of_template = |path: &&PathBuf| error.path == Some(shown(path));
        let template = self.template.as_ref().filter(of_template);
        template.unwrap_or(&self.path)
    }
}

/// Saves the picture or text of the clipboard.
pub struct CreateFromClipboard {
    parent: PathBuf,
    name: Option<String>,
    /// As it was at the first attempt.
    content: Option<Content>,
}

impl CreateFromClipboard {
    /// `name` is without extension. Without one, the file is named after the date and time.
    pub fn new(parent: &Path, name: Option<String>) -> Result<Self> {
        if let Some(name) = &name {
            // An extension follows, so a dot at the end is no problem, but looks like a mistake.
            names::check(name)?;
        }
        Ok(Self {
            parent: parent.to_owned(),
            name,
            content: None,
        })
    }

    #[cfg(test)]
    pub(super) fn with(mut self, content: Content) -> Self {
        self.content = Some(content);
        self
    }
}

impl Work for CreateFromClipboard {
    fn run(&mut self, tools: &Tools<'_>) -> Result<Vec<ErrorInfo>> {
        if self.content.is_none() {
            // Nothing to save is a fact about the clipboard and not about a file.
            self.content = Some(clipboard::read()?.ok_or(ErrorCode::NotFound)?);
        }
        let Some(content) = &self.content else {
            return Err(ErrorCode::NotFound.into());
        };
        let name = self.name.get_or_insert_with(date_and_time);
        let target = self.parent.join(format!("{name}.{}", content.extension));
        let staging = match Staging::new(tools, &self.parent) {
            Ok(staging) => staging,
            Err(error) => return Ok(vec![error]),
        };
        let prepared = staging.path.join("file");
        if let Err(error) = shortcut::write_new(&prepared, &content.bytes) {
            return Ok(vec![error.at(shown(&target))]);
        }
        let names = Names::from([(prepared.clone(), target.clone())]);
        let entry = numbered(prepared, target);
        let (errors, _) = split(staging.place(tools, vec![entry], &names));
        tools.control.check()?;
        Ok(errors)
    }
}

/// `2026-12-30 153012`, the same in every language.
#[cfg(windows)]
fn date_and_time() -> String {
    // SAFETY: No conditions.
    let now = unsafe { windows::Win32::System::SystemInformation::GetLocalTime() };
    format!(
        "{:04}-{:02}-{:02} {:02}{:02}{:02}",
        now.wYear, now.wMonth, now.wDay, now.wHour, now.wMinute, now.wSecond
    )
}

#[cfg(not(windows))]
fn date_and_time() -> String {
    let now = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH);
    now.map_or(0, |now| now.as_secs()).to_string()
}

/// Creates a shortcut to each item in a folder.
pub struct CreateShortcut {
    items: Vec<PathBuf>,
    folder: PathBuf,
}

impl CreateShortcut {
    pub fn new(items: Vec<PathBuf>, folder: &Path) -> Self {
        Self {
            items,
            folder: folder.to_owned(),
        }
    }
}

impl Work for CreateShortcut {
    fn run(&mut self, tools: &Tools<'_>) -> Result<Vec<ErrorInfo>> {
        self.create(tools, &shortcut::contents)
    }

    fn split(&mut self, chosen: &[usize]) -> Option<Box<dyn Work>> {
        Some(Box::new(Self {
            items: take_chosen(&mut self.items, chosen),
            folder: self.folder.clone(),
        }))
    }
}

impl CreateShortcut {
    pub(super) fn create(
        &mut self,
        tools: &Tools<'_>,
        contents: &dyn Fn(&Path) -> Result<Vec<u8>>,
    ) -> Result<Vec<ErrorInfo>> {
        tools.watch.phase(Phase::Preparing);
        let staging = match Staging::new(tools, &self.folder) {
            Ok(staging) => staging,
            Err(error) => return Ok(vec![error]),
        };
        let mut errors = vec![];
        let mut again = vec![];
        let mut entries = vec![];
        let mut names = Names::new();
        for (number, item) in std::mem::take(&mut self.items).into_iter().enumerate() {
            tools.control.check()?;
            let prepared = staging.path.join(number.to_string());
            let written = contents(&item)
                .and_then(|bytes| shortcut::write_new(&prepared, &bytes))
                .and_then(|()| {
                    let flushed = tools.disk.flush(&[&prepared]);
                    flushed.map_err(|e| failed(&e, &prepared))
                });
            match written {
                Ok(()) => {
                    names.insert(prepared.clone(), item.clone());
                    entries.push(numbered(prepared, self.folder.join(name_for(&item))));
                }
                Err(error) => {
                    count_one(tools);
                    errors.push(ErrorInfo {
                        path: Some(shown(&item)),
                        ..error
                    });
                    again.push(item);
                }
            }
        }
        let (failed, left) = split(staging.place(tools, entries, &names));
        errors.extend(failed);
        again.extend(left.iter().filter_map(|entry| names.remove(&entry.source)));
        self.items = again;
        tools.control.check()?;
        Ok(errors)
    }
}

/// `报告.docx.lnk`; Windows never shows the last extension. A long name is shortened.
fn name_for(item: &Path) -> std::ffi::OsString {
    let name = item.file_name().map_or_else(
        || {
            // A drive, `C:\`.
            let letters = shown(item);
            let letters = letters.split(':').next().unwrap_or_default();
            letters.replace(['\\', '/', '?', '*'], "").into()
        },
        ToOwned::to_owned,
    );
    names::with_ending(&name, ".lnk")
}

/// The item gets a number when its name is taken.
fn numbered(source: PathBuf, target: PathBuf) -> Entry {
    Entry {
        source,
        target,
        decision: Some(Resolution::KeepBoth.into()),
    }
}

fn folder_of(path: &Path) -> &Path {
    path.parent().unwrap_or(path)
}
