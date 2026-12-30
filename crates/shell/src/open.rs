//! Opens files with their applications.

use crate::apps::{DefaultApp, association};
use crate::execute::{Start, owner, starts_by_itself};
use crate::explorer::{MAX_STARTS, groups};
use crate::items::{each, extension};
use crate::system::{System, Windows};
use crate::{items, registry, sta};
use gf_contracts::shell::Open;
use gf_contracts::{Empty, ErrorCode};
use gf_runtime::{Builder, NativeWindow, Result};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use windows::Win32::UI::Shell::{
    ASSOCSTR_APPID, ASSOCSTR_DELEGATEEXECUTE, ASSOCSTR_DROPTARGET, ASSOCSTR_PROGID,
};

/// Files for an application that takes several, but through its command line.
const MAX_IN_COMMANDS: usize = 100;

pub fn register(builder: &mut Builder) {
    builder.command::<Open>(|context, params| {
        let paths = items::paths(context, &params.items)?;
        let owner = owner(context);
        sta::run(move || match params.app {
            Some(app) => open_with(&Windows, &paths, &app, takes_with),
            None => {
                let mut known = HashMap::new();
                open(&Windows, owner, &paths, |path| opener(path, &mut known))
            }
        })?;
        Ok(Empty {})
    });
}

/// What opens a file unless the person chooses something else.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct Opener {
    app: String,
    takes: Takes,
}

/// What an application does with several files at once.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum Takes {
    /// It may open only the first one.
    One,
    /// Windows starts it for each file.
    Each,
    /// So many files are one start.
    Together(usize),
}

impl Takes {
    fn starts(self, files: usize) -> usize {
        match self {
            Self::Together(limit) if files <= limit => 1,
            _ => files,
        }
    }
}

/// Opens every item, also after one that failed. None when that would be too many starts.
fn open(
    system: &impl System,
    owner: NativeWindow,
    paths: &[PathBuf],
    mut opener: impl FnMut(&Path) -> Option<Opener>,
) -> Result<()> {
    if let [path] = paths {
        return open_one(system, owner, path);
    }
    let too_many = |groups: &[(Option<Opener>, Vec<PathBuf>)]| {
        let starts = groups.iter().map(|(opener, group)| {
            let takes = opener.as_ref().map_or(Takes::One, |opener| opener.takes);
            takes.starts(group.len())
        });
        starts.sum::<usize>() > MAX_STARTS
    };
    // First by the types alone: whether each item is a folder takes long for many of them.
    if too_many(&groups(paths, &mut opener)) {
        return Err(ErrorCode::TooLarge.into());
    }
    let groups = groups(paths, |path| opener(path).filter(|_| !path.is_dir()));
    if too_many(&groups) {
        return Err(ErrorCode::TooLarge.into());
    }
    each(groups, |(opener, group)| {
        let one_by_one = opener.is_none_or(|opener| opener.takes == Takes::One);
        if group.len() > 1 && !one_by_one {
            match system.hand_over(&group, None) {
                // One after the other may still work, when they are few.
                Err(error) if error.code != ErrorCode::Cancelled && group.len() <= MAX_STARTS => {}
                result => return result,
            }
        }
        each(&group, |path| open_one(system, owner, path))
    })
}

fn open_one(system: &impl System, owner: NativeWindow, path: &Path) -> Result<()> {
    match system.start(&Start::new(owner, path, "")) {
        // Nothing opens this type yet.
        Err(error) if error.code == ErrorCode::Unsupported => system.choose_app(owner, path),
        result => result,
    }
}

/// By the type alone: `None` for what starts by itself or has no type. Windows is asked once for each type.
fn opener(path: &Path, known: &mut HashMap<String, Option<Opener>>) -> Option<Opener> {
    let extension = extension(path);
    if extension.is_empty() || starts_by_itself(&extension) {
        return None;
    }
    let find = |extension: &String| {
        let app = DefaultApp::of(extension);
        Some(Opener {
            app: app.package.or(app.program)?,
            takes: takes(extension),
        })
    };
    let entry = known.entry(extension);
    let opener = entry.or_insert_with_key(find);
    opener.clone()
}

fn takes(extension: &str) -> Takes {
    let has = |about| association(extension, about).is_some();
    let class = association(extension, ASSOCSTR_PROGID).unwrap_or_default();
    let key = format!("{class}\\shell\\open");
    model(
        registry::class_text(&key, "MultiSelectModel").as_deref(),
        has(ASSOCSTR_APPID) || has(ASSOCSTR_DROPTARGET) || has(ASSOCSTR_DELEGATEEXECUTE),
    )
}

/// The same for an application that the person chose, by its identifier.
fn takes_with(app: &str) -> Takes {
    let Some(name) = Path::new(app).file_name().filter(|_| app.contains('\\')) else {
        // A packaged application.
        return Takes::Together(usize::MAX);
    };
    let key = format!("Applications\\{}\\shell\\open", name.to_string_lossy());
    model(
        registry::class_text(&key, "MultiSelectModel").as_deref(),
        false,
    )
}

/// `object`: the application gets the files as an object, not in its command line.
fn model(registered: Option<&str>, object: bool) -> Takes {
    match registered {
        Some("Single") => Takes::One,
        Some("Document") => Takes::Each,
        None if !object => Takes::Each,
        _ if object => Takes::Together(usize::MAX),
        _ => Takes::Together(MAX_IN_COMMANDS),
    }
}

fn open_with(
    system: &impl System,
    paths: &[PathBuf],
    app: &str,
    takes: impl Fn(&str) -> Takes,
) -> Result<()> {
    if paths.len() == 1 {
        return system.hand_over(paths, Some(app));
    }
    let takes = takes(app);
    if takes.starts(paths.len()) > MAX_STARTS {
        return Err(ErrorCode::TooLarge.into());
    }
    if takes == Takes::One {
        return each(paths.chunks(1), |path| system.hand_over(path, Some(app)));
    }
    system.hand_over(paths, Some(app))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::system::tests::{Call, Notes};
    use std::time::{Duration, Instant};

    fn paths(names: &[&str]) -> Vec<PathBuf> {
        names.iter().map(PathBuf::from).collect()
    }

    /// Pictures go to one start, texts to one start each. Drawings open one at a time.
    fn known(path: &Path) -> Option<Opener> {
        let (app, takes) = match extension(path).as_str() {
            "jpg" | "png" => ("Photos", Takes::Together(usize::MAX)),
            "mp4" => ("Player", Takes::Together(MAX_IN_COMMANDS)),
            "txt" => ("Editor", Takes::Each),
            "dwg" => ("Drawings", Takes::One),
            _ => return None,
        };
        let app = app.to_owned();
        Some(Opener { app, takes })
    }

    fn start(name: &str) -> Call {
        Call::Start(Start::new(0, Path::new(name), ""))
    }

    fn together(names: &[&str]) -> Call {
        Call::HandOver(paths(names), None)
    }

    #[test]
    fn files_of_one_application_open_together_in_their_order() {
        let mixed = paths(&["1.jpg", "2.txt", "3.lnk", "4.PNG", "5.lnk", "6.txt"]);
        let notes = Notes::default();
        assert_eq!(open(&notes, 0, &mixed, known), Ok(()));
        let expected = [
            together(&["1.jpg", "4.PNG"]),
            together(&["2.txt", "6.txt"]),
            start("3.lnk"),
            start("5.lnk"),
        ];
        assert_eq!(*notes.calls.borrow(), expected);
    }

    #[test]
    fn files_open_one_by_one_when_the_application_does_not_take_them() {
        let two = paths(&["1.jpg", "2.jpg"]);
        let notes = Notes::failing(&[ErrorCode::NotFound]);
        assert_eq!(open(&notes, 0, &two, known), Ok(()));
        let expected = [
            together(&["1.jpg", "2.jpg"]),
            start("1.jpg"),
            start("2.jpg"),
        ];
        assert_eq!(*notes.calls.borrow(), expected);

        let many = vec![PathBuf::from("1.jpg"); MAX_STARTS + 1];
        let notes = Notes::failing(&[ErrorCode::NotFound]);
        assert_eq!(
            open(&notes, 0, &many, known),
            Err(ErrorCode::NotFound.into())
        );
        assert_eq!(notes.calls.borrow().len(), 1);
    }

    #[test]
    fn the_person_chooses_when_nothing_opens_the_type() {
        let file = paths(&["a.xyz"]);
        let notes = Notes::failing(&[ErrorCode::Unsupported, ErrorCode::Cancelled]);
        let result = open(&notes, 0, &file, known);
        assert_eq!(result, Err(ErrorCode::Cancelled.into()));
        let asked = Call::ChooseApp("a.xyz".into());
        assert_eq!(*notes.calls.borrow(), [start("a.xyz"), asked]);
        // Any other failure asks nothing.
        let notes = Notes::failing(&[ErrorCode::NotFound]);
        assert_eq!(
            open(&notes, 0, &file, known),
            Err(ErrorCode::NotFound.into())
        );
        assert_eq!(notes.calls.borrow().len(), 1);
    }

    #[test]
    fn nothing_opens_when_it_would_be_too_many_windows() {
        let result = |name: &str, number: usize| {
            let notes = Notes::default();
            let result = open(&notes, 0, &vec![PathBuf::from(name); number], known);
            (result.map_err(|error| error.code), notes.calls.take().len())
        };
        let too_many = (Err(ErrorCode::TooLarge), 0);
        assert_eq!(result("a.lnk", 15), (Ok(()), 15));
        assert_eq!(result("a.lnk", 16), too_many);
        assert_eq!(result("a.txt", 15), (Ok(()), 1));
        assert_eq!(result("a.txt", 16), too_many);
        assert_eq!(result("a.mp4", 100), (Ok(()), 1));
        assert_eq!(result("a.mp4", 101), too_many);
        assert_eq!(result("a.jpg", 5000), (Ok(()), 1));
        assert_eq!(result("a.dwg", 15), (Ok(()), 15));
        assert_eq!(result("a.dwg", 16), too_many);

        let many = paths(&["a.txt"; 16]);
        let notes = Notes::default();
        let one_each = open_with(&notes, &many, "C:\\a.exe", |_| Takes::Each);
        assert_eq!(one_each, Err(ErrorCode::TooLarge.into()));
        assert_eq!(notes.calls.borrow().len(), 0);
        let together = |_: &str| Takes::Together(100);
        assert_eq!(open_with(&notes, &many, "Photos!App", together), Ok(()));
        assert_eq!(notes.calls.take().len(), 1);
    }

    /// Asking 100,000 times whether an item is a folder took most of a minute.
    #[test]
    fn too_many_items_are_refused_at_once() {
        let folder = crate::items::tests::temp_dir();
        let many: Vec<_> = (0..100_000)
            .map(|number| folder.join(format!("{number}.txt")))
            .collect();
        let begin = Instant::now();
        let refused = open(&Notes::default(), 0, &many, known);
        assert_eq!(refused, Err(ErrorCode::TooLarge.into()));
        assert!(begin.elapsed() < Duration::from_secs(5));
    }

    #[test]
    fn an_application_for_one_file_starts_for_each() {
        let two = paths(&["1.dwg", "2.dwg"]);
        let notes = Notes::default();
        assert_eq!(open(&notes, 0, &two, known), Ok(()));
        assert_eq!(notes.calls.take(), [start("1.dwg"), start("2.dwg")]);

        let app = Some("C:\\a.exe".to_owned());
        assert_eq!(open_with(&notes, &two, "C:\\a.exe", |_| Takes::One), Ok(()));
        let each = |name| Call::HandOver(paths(&[name]), app.clone());
        assert_eq!(notes.calls.take(), [each("1.dwg"), each("2.dwg")]);
    }

    #[test]
    fn a_folder_that_is_named_like_a_file_opens_as_a_folder() {
        let folder =
            crate::items::tests::temp_dir().join(format!("gf-open-{}.jpg", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let mixed = vec!["1.jpg".into(), folder.clone(), "2.jpg".into()];
        let notes = Notes::default();
        let opened = open(&notes, 0, &mixed, known);
        std::fs::remove_dir(&folder).unwrap();
        assert_eq!(opened, Ok(()));
        let folder = Call::Start(Start::new(0, &folder, ""));
        assert_eq!(notes.calls.take(), [together(&["1.jpg", "2.jpg"]), folder]);
    }

    #[test]
    fn the_registered_model_says_how_many_files_are_one_start() {
        let all = Takes::Together(usize::MAX);
        assert_eq!(model(None, false), Takes::Each);
        assert_eq!(model(None, true), all);
        assert_eq!(model(Some("Player"), false), Takes::Together(100));
        assert_eq!(model(Some("Player"), true), all);
        assert_eq!(model(Some("Document"), true), Takes::Each);
        assert_eq!(model(Some("Single"), true), Takes::One);
        assert_eq!(takes_with("Microsoft.Photos_8wekyb3d8bbwe!App"), all);
        assert_eq!(takes_with("C:\\没有这个应用.exe"), Takes::Each);
    }

    #[test]
    fn programs_and_shortcuts_start_by_themselves() {
        let opener = |path: &Path| opener(path, &mut HashMap::new());
        for name in ["C:\\a.exe", "C:\\a.LNK", "C:\\a.url", "C:\\README"] {
            assert_eq!(opener(Path::new(name)), None);
        }
    }

    #[test]
    fn windows_is_asked_once_for_each_type() {
        let kept = Opener {
            app: "Editor".to_owned(),
            takes: Takes::Together(7),
        };
        let mut known = HashMap::from([("txt".to_owned(), Some(kept.clone()))]);
        assert_eq!(opener(Path::new("C:\\3.TXT"), &mut known), Some(kept));
    }
}
