//! One folder that can be reached by two paths, as a drive and its share in the network.

use super::*;
use std::ffi::OsString;
use std::io;

/// Nothing on the disk tells that `alias` is the folder `real`.
struct Shared {
    disk: Faulty<Real>,
    alias: PathBuf,
    real: PathBuf,
}

impl Shared {
    fn real(&self, path: &Path) -> PathBuf {
        path.strip_prefix(&self.alias)
            .map_or_else(|_| path.to_owned(), |below| self.real.join(below))
    }

    fn one_drive(&self, a: &Path, b: &Path) -> io::Result<()> {
        if a.starts_with(&self.alias) == b.starts_with(&self.alias) {
            return Ok(());
        }
        Err(ErrorKind::CrossesDevices.into())
    }
}

impl Disk for Shared {
    fn facts(&self, path: &Path) -> io::Result<Facts> {
        self.disk.facts(&self.real(path))
    }
    fn list(&self, folder: &Path) -> io::Result<Vec<(OsString, Facts)>> {
        self.disk.list(&self.real(folder))
    }
    fn create_folder(&self, path: &Path, like: Option<&Path>) -> io::Result<()> {
        let like = like.map(|like| self.real(like));
        self.disk.create_folder(&self.real(path), like.as_deref())
    }
    fn copy(&self, from: &Path, to: &Path, step: &mut dyn FnMut(u64) -> Result<()>) -> Result<()> {
        self.disk.copy(&self.real(from), &self.real(to), step)
    }
    fn flush(&self, files: &[&Path]) -> io::Result<()> {
        let files: Vec<_> = files.iter().map(|file| self.real(file)).collect();
        let files: Vec<&Path> = files.iter().map(|file| &**file).collect();
        self.disk.flush(&files)
    }
    fn same_contents(
        &self,
        a: &Path,
        b: &Path,
        step: &mut dyn FnMut(u64) -> Result<()>,
    ) -> Result<bool> {
        self.disk.same_contents(&self.real(a), &self.real(b), step)
    }
    fn rename(&self, from: &Path, to: &Path) -> io::Result<()> {
        self.one_drive(from, to)?;
        self.disk.rename(&self.real(from), &self.real(to))
    }
    fn replace(&self, from: &Path, to: &Path) -> io::Result<()> {
        self.one_drive(from, to)?;
        self.disk.replace(&self.real(from), &self.real(to))
    }
    fn finish_folder(&self, path: &Path, like: &Facts) -> io::Result<()> {
        self.disk.finish_folder(&self.real(path), like)
    }
    fn set_attributes(&self, path: &Path, attributes: u32) -> io::Result<()> {
        self.disk.set_attributes(&self.real(path), attributes)
    }
    fn remove_file(&self, path: &Path, expected: &Facts) -> Result<()> {
        self.disk.remove_file(&self.real(path), expected)
    }
    fn remove_folder(&self, path: &Path) -> io::Result<()> {
        self.disk.remove_folder(&self.real(path))
    }
    fn recycle(&self, path: &Path) -> Result<PathBuf> {
        self.disk.recycle(&self.real(path))
    }
    fn bin_limit(&self, path: &Path) -> Option<u64> {
        self.disk.bin_limit(&self.real(path))
    }
    fn unrecycle(&self, recycled: &Path, to: &Path) -> io::Result<()> {
        self.disk.unrecycle(recycled, &self.real(to))
    }
}

/// FAT drives have no numbers for their items, and network locations no recycle bin.
#[test]
fn an_item_that_would_replace_itself_by_another_path_stays() {
    for numbers in [false, true] {
        for bin in [false, true] {
            for (source, target) in [("a/x", "share/x"), ("share/x", "a/x"), ("a", "share")] {
                for mode in [Mode::Move, Mode::Copy] {
                    for resolution in [Resolution::Replace, Resolution::KeepBoth] {
                        let place = Place::new();
                        place.put("a/x", "the only one");
                        place.put("a/f/y", "another one");
                        let mut disk = place.disk();
                        if !numbers {
                            disk = disk.unnumbered();
                        }
                        if !bin {
                            disk = disk.with_bin(None);
                        }
                        let disk = Shared {
                            disk,
                            alias: place.at("share"),
                            real: place.at("a"),
                        };
                        let way = Way { mode, ..COPY }.rest(resolution);
                        let entries = vec![place.entry(source, target)];
                        let (outcome, _) = way.run(&disk, entries);
                        let what = format!(
                            "{numbers} {bin} {source} {mode:?} {resolution:?} {:?}",
                            codes(&outcome)
                        );
                        let files = place.files("");
                        let mut texts: Vec<_> = files.iter().map(|(_, text)| &**text).collect();
                        texts.dedup();
                        texts.sort_unstable();
                        texts.dedup();
                        assert_eq!(texts, ["another one", "the only one"], "{what}");
                        if resolution == Resolution::Replace {
                            assert_eq!(place.text("a/x"), "the only one", "{what}");
                            assert_eq!(place.text("a/f/y"), "another one", "{what}");
                        }
                        no_temporary_files(&place);
                    }
                }
            }
        }
    }
}
