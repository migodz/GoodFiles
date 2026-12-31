//! What an archive will bring into a folder, and whether that is there already. Nothing is
//! unpacked for this.

use super::{Data, Entry, Format, Kind, Listing, Visit, read, receive, safe};
use crate::control::Control;
use crate::names::key;
use crate::paths::failed;
use gf_contracts::{ErrorCode, ErrorInfo, Secret};
use gf_runtime::Result;
use std::collections::HashSet;
use std::ffi::OsStr;
use std::fs::File;
use std::io::Read;
use std::path::Path;
use std::time::SystemTime;

/// Something that will lie outermost.
#[derive(Debug, PartialEq, Eq)]
pub struct Outer {
    /// As it will be on the disk, unless another one gets the same name.
    pub name: String,
    /// The path of the entry; `None` for a folder.
    pub file: Option<String>,
    pub size: u64,
    pub modified: Option<SystemTime>,
}

/// `chosen` are paths in the archive; without any, everything is meant.
pub fn outermost(listing: &Listing, chosen: &[String]) -> Vec<Outer> {
    let chosen: HashSet<String> = chosen.iter().map(|path| safe::plain(path)).collect();
    let is_chosen = |path: &str| {
        let above = path.match_indices('/').map(|(at, _)| at);
        let mut above = above.chain([path.len()]);
        chosen.is_empty() || above.any(|end| chosen.contains(&path[..end]))
    };
    let mut seen = HashSet::new();
    let mut found = vec![];
    for entry in &listing.entries {
        if entry.kind == Kind::Special || !is_chosen(&entry.path) {
            continue;
        }
        // What is refused will not be there.
        let mut parts = safe::parts(&entry.path).unwrap_or_default().into_iter();
        let Some(first) = parts.next() else {
            continue;
        };
        if !seen.insert(key(OsStr::new(&first.name))) {
            continue;
        }
        let itself = parts.next().is_none();
        found.push(Outer {
            name: first.name,
            file: (itself && entry.kind == Kind::File).then(|| entry.path.clone()),
            size: entry
                .size
                .filter(|_| itself && entry.kind == Kind::File)
                .unwrap_or_default(),
            modified: entry.modified.filter(|_| itself),
        });
    }
    found
}

/// Whether a file has the contents of an entry. `step` as in [`crate::disk::Disk::copy`].
pub fn has_contents(
    archive: &Path,
    entry: &str,
    password: Option<&Secret>,
    file: &Path,
    control: &Control,
    step: &mut dyn FnMut(u64) -> Result<()>,
) -> Result<bool> {
    let mut comparing = Comparing {
        entry,
        file: File::open(file).map_err(|e| failed(&e, file))?,
        step,
        same: None,
    };
    let result = read(
        archive,
        Format::detect(archive)?,
        password,
        (control, false),
        &mut comparing,
    );
    match (comparing.same, result) {
        (Some(same), _) => Ok(same),
        (None, Ok(())) => Err(ErrorCode::NotFound.into()),
        (None, Err(error)) => Err(error),
    }
}

struct Comparing<'a> {
    entry: &'a str,
    file: File,
    step: &'a mut dyn FnMut(u64) -> Result<()>,
    same: Option<bool>,
}

/// Ends the reading once the answer is known.
fn enough() -> ErrorInfo {
    ErrorCode::Cancelled.into()
}

impl Visit for Comparing<'_> {
    fn wants(&self, entry: &Entry) -> bool {
        self.same.is_none() && entry.path == self.entry
    }

    fn entry(&mut self, entry: &Entry, data: &mut Data<'_>) -> Result<()> {
        if self.same.is_some() {
            return Err(enough());
        }
        if entry.path != self.entry || entry.kind != Kind::File {
            return Ok(());
        }
        let mut buffer = vec![];
        receive(data, &mut |piece| {
            (self.step)(piece.len() as u64)?;
            buffer.resize(piece.len(), 0);
            let read = super::fill(&mut self.file, &mut buffer);
            let length = read.map_err(|e| ErrorInfo::from_io(&e))?;
            if buffer[..length] == *piece {
                return Ok(());
            }
            self.same = Some(false);
            Err(enough())
        })?;
        let rest = self.file.read(&mut [0]);
        self.same = Some(rest.map_err(|e| ErrorInfo::from_io(&e))? == 0);
        Err(enough())
    }

    fn skip(&mut self, _: u64) -> Result<()> {
        (self.step)(0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_what_will_be_there_is_told() {
        let entry = |path: &str, kind| Entry {
            path: path.into(),
            kind,
            size: Some(5),
            modified: None,
            attributes: 0,
            encrypted: false,
        };
        let listing = Listing {
            entries: vec![
                entry("a/b/c", Kind::File),
                entry("a", Kind::Folder),
                entry("../x", Kind::File),
                entry("link", Kind::Special),
                entry("what?", Kind::File),
                entry("empty", Kind::Folder),
            ],
            ..Listing::default()
        };
        let found = |chosen: &[&str]| {
            let chosen: Vec<String> = chosen.iter().map(|path| (*path).into()).collect();
            let found = outermost(&listing, &chosen).into_iter();
            found
                .map(|outer| (outer.name, outer.file, outer.size))
                .collect::<Vec<_>>()
        };
        let folder = |name: &str| (name.to_owned(), None, 0);
        let file = ("what_".to_owned(), Some("what?".to_owned()), 5);
        let all = found(&[]);
        assert_eq!(all[..2], [folder("a"), file.clone()]);
        assert_eq!((all[2].0.as_str(), all.len()), ("empty", 3));
        assert_eq!(found(&["a/b", "what?"]), [folder("a"), file]);
        assert_eq!(found(&["a/c"]), []);
    }
}
