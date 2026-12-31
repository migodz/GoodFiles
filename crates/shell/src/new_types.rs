//! Document types that applications have registered for "New".

use crate::registry::Key;
use crate::{apps, facts, icon, items, native, sta};
use gf_contracts::path_text;
use gf_contracts::shell::{GetNewFileTypes, NewFileType, NewFileTypes};
use gf_runtime::{Builder, data_folder};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::{Path, PathBuf};
use windows::Win32::Storage::FileSystem::FILE_ATTRIBUTE_NORMAL;
use windows::Win32::UI::Shell::{
    ASSOCSTR_PROGID, FOLDERID_CommonTemplates, FOLDERID_Templates, KF_FLAG_DEFAULT,
    SHGetKnownFolderPath,
};

pub fn register(builder: &mut Builder) {
    builder.command::<GetNewFileTypes>(|_, _| {
        sta::run(|| {
            let chosen = |extension: &str| apps::association(extension, ASSOCSTR_PROGID);
            let found = registered(&Key::classes(), &chosen);
            let folders = template_folders();
            Ok(NewFileTypes {
                types: found
                    .into_iter()
                    .filter_map(|(extension, source)| new_type(&extension, source, &folders))
                    .collect(),
            })
        })
    });
}

/// What a new document starts with.
#[derive(Debug, PartialEq, Eq)]
enum Source {
    Nothing,
    /// A path, or a name in one of the folders for templates.
    File(PathBuf),
    Contents(Vec<u8>),
}

/// The extensions, without the dot, that have an entry. An application registers it below its
/// class, `.docx\Word.Document.12\ShellNew`, so that it counts only while it opens the type.
fn registered(classes: &Key, chosen: &dyn Fn(&str) -> Option<String>) -> Vec<(String, Source)> {
    let types = classes.names().filter(|name| name.starts_with('.'));
    let types = types.filter_map(|name| {
        let key = classes.open(&name)?;
        let candidates: Vec<_> = key
            .names()
            .filter_map(|inside| {
                if inside.eq_ignore_ascii_case("ShellNew") {
                    return Some((None, key.open(&inside)?));
                }
                let entry = key.open(&inside)?.open("ShellNew")?;
                Some((Some(inside), entry))
            })
            .collect();
        let extension = name[1..].to_lowercase();
        // Asked only for the few types that have an entry: it takes a while.
        let class = (!candidates.is_empty())
            .then(|| chosen(&extension).or_else(|| key.text("")))?
            .filter(|class| !class.is_empty())?;
        let of_class = candidates.iter().find(|(of, _)| {
            let of = of.as_ref();
            of.is_some_and(|of| of.eq_ignore_ascii_case(&class))
        });
        let (_, entry) = of_class.or_else(|| candidates.iter().find(|(of, _)| of.is_none()))?;
        Some((extension, source(entry)?))
    });
    types.collect()
}

fn source(entry: &Key) -> Option<Source> {
    // These run a program instead of making a file, such as the assistant for shortcuts.
    if entry.bytes("Command").is_some() || entry.bytes("Handler").is_some() {
        return None;
    }
    if let Some(file) = entry.text("FileName").filter(|file| !file.is_empty()) {
        return Some(Source::File(file.into()));
    }
    if let Some((bytes, is_text)) = entry.bytes("Data") {
        return Some(Source::Contents(if is_text {
            let units = bytes.as_chunks::<2>().0.iter();
            let units: Vec<_> = units.map(|unit| u16::from_le_bytes(*unit)).collect();
            items::text(&units).into_bytes()
        } else {
            bytes
        }));
    }
    entry.bytes("NullFile").map(|_| Source::Nothing)
}

/// In the order in which Windows looks into them.
fn template_folders() -> Vec<PathBuf> {
    let known = [FOLDERID_Templates, FOLDERID_CommonTemplates].map(|folder| {
        // SAFETY: the text is allocated for the caller.
        unsafe {
            let path = SHGetKnownFolderPath(&folder, KF_FLAG_DEFAULT, None).ok()?;
            Some(PathBuf::from(native::owned(path)))
        }
    });
    let windows = std::env::var_os("windir").map(|windows| Path::new(&windows).join("ShellNew"));
    known.into_iter().flatten().chain(windows).collect()
}

fn new_type(extension: &str, source: Source, folders: &[PathBuf]) -> Option<NewFileType> {
    let template = match source {
        Source::Nothing => None,
        Source::File(file) => Some(find(&file, folders)?),
        Source::Contents(contents) => {
            let folder = data_folder().join("templates");
            Some(keep(&folder, extension, &contents).ok()?)
        }
    };
    let name = PathBuf::from(format!("a.{extension}"));
    Some(NewFileType {
        extension: format!(".{extension}"),
        label: facts::type_name(&name, Some(FILE_ATTRIBUTE_NORMAL))?,
        icon: icon::of_type(extension),
        template: template.map(path_text),
    })
}

/// An absolute path takes the place of the folder.
fn find(file: &Path, folders: &[PathBuf]) -> Option<PathBuf> {
    let places = folders.iter().map(|folder| folder.join(file));
    places.into_iter().find(|place| place.is_file())
}

/// Writes contents from the registry to a file, once. The name depends on them, so that a file
/// that is being copied never changes.
fn keep(folder: &Path, extension: &str, contents: &[u8]) -> std::io::Result<PathBuf> {
    let mut hasher = DefaultHasher::new();
    contents.hash(&mut hasher);
    let path = folder.join(format!("{:016x}.{extension}", hasher.finish()));
    if std::fs::read(&path).is_ok_and(|kept| kept == contents) {
        return Ok(path);
    }
    std::fs::create_dir_all(folder)?;
    // Two windows may do this at once. The one that comes second finds the file in place.
    let part = path.with_extension(format!("{}.part", std::process::id()));
    std::fs::write(&part, contents)?;
    if std::fs::rename(&part, &path).is_err() {
        std::fs::metadata(&path)?;
    }
    Ok(path)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::registry::tests::Scratch;
    use crate::testing::Folder;

    #[test]
    fn entries_of_applications_are_understood() {
        let scratch = Scratch::new("new");
        for (key, value, contents) in [
            (".empty", "", Ok("a")),
            (".empty\\ShellNew", "NullFile", Ok("")),
            // Of two applications, the one that opens the type counts.
            (".DOCX", "", Ok("Word.Document.12")),
            (
                ".DOCX\\Word.Document.12\\ShellNew",
                "FileName",
                Ok("word.docx"),
            ),
            (".DOCX\\Other\\ShellNew", "NullFile", Ok("")),
            (".odt", "", Ok("Other")),
            (".odt\\Other\\ShellNew", "NullFile", Ok("")),
            (".odt\\Chosen\\ShellNew", "FileName", Ok("chosen.odt")),
            (".rtf", "", Ok("a")),
            (".rtf\\ShellNew", "Data", Ok("{\\rtf1}")),
            (".zip", "", Ok("CompressedFolder")),
            (
                ".zip\\CompressedFolder\\ShellNew",
                "Data",
                Err(&b"PK\x05\x06\0"[..]),
            ),
            // Runs a program.
            (".lnk", "", Ok("lnkfile")),
            (".lnk\\ShellNew", "Handler", Ok("{ceefea1b}")),
            (".lnk\\ShellNew", "NullFile", Ok("")),
            (".contact", "", Ok("a")),
            (".contact\\ShellNew", "Command", Ok("wab.exe")),
            // Left behind by an application that was removed.
            (".gone\\Gone\\ShellNew", "NullFile", Ok("")),
            (".nothing", "", Ok("a")),
            (".nothing\\ShellNew", "ItemName", Ok("a")),
            ("noextension\\ShellNew", "NullFile", Ok("")),
        ] {
            scratch.set(key, value, contents);
        }
        let chosen = |extension: &str| (extension == "odt").then(|| "Chosen".to_owned());
        let mut found = registered(&scratch.key(), &chosen);
        found.sort_by(|a, b| a.0.cmp(&b.0));
        let expected = [
            ("docx", Source::File("word.docx".into())),
            ("empty", Source::Nothing),
            ("odt", Source::File("chosen.odt".into())),
            ("rtf", Source::Contents(b"{\\rtf1}".to_vec())),
            ("zip", Source::Contents(b"PK\x05\x06\0".to_vec())),
        ];
        let expected = expected.map(|(extension, source)| (extension.to_owned(), source));
        assert_eq!(found, expected);
    }

    #[test]
    fn templates_are_looked_for_in_their_folders() {
        let folder = Folder::new("templates");
        let second = folder.file("2\\a.docx", b"");
        let folders = [folder.path().join("1"), folder.path().join("2")];
        assert_eq!(find(Path::new("a.docx"), &folders), Some(second.clone()));
        assert_eq!(find(&second, &folders), Some(second));
        assert_eq!(find(Path::new("b.docx"), &folders), None);
    }

    #[test]
    fn contents_from_the_registry_become_a_file() {
        let folder = Folder::new("templates");
        let place = folder.path().join("templates");
        let first = keep(&place, "rtf", b"{\\rtf1}").unwrap();
        assert_eq!(keep(&place, "rtf", b"{\\rtf1}").unwrap(), first);
        assert_ne!(keep(&place, "rtf", b"{\\rtf2}").unwrap(), first);
        assert_eq!(std::fs::read(first).unwrap(), b"{\\rtf1}");
        assert_eq!(std::fs::read_dir(place).unwrap().count(), 2);
    }

    #[test]
    fn a_type_has_a_name() {
        let types = sta::run(|| Ok(new_type("txt", Source::Nothing, &[]))).unwrap();
        let text = types.unwrap();
        assert_eq!((text.extension.as_str(), text.template), (".txt", None));
        assert!(!text.label.is_empty());
        let missing = Source::File("没有.docx".into());
        let missing = sta::run(|| Ok(new_type("docx", missing, &[]).is_none()));
        assert_eq!(missing, Ok(true));
    }
}
