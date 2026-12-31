//! From what a start asks for to what the interface shows.

use crate::args::Location;
use gf_contracts::app::OpenRequested;
use std::path::Path;
use std::sync::mpsc::{self, Receiver};

/// Finds out whether the location is a file, which is shown selected in its folder. A server
/// that does not answer can make this take minutes: not for the window thread, and no window
/// waits for it.
pub fn resolve(location: &Location) -> Option<OpenRequested> {
    resolve_with(location, |path| Path::new(path).is_file())
}

/// The answer arrives when it is known.
pub fn resolve_soon(location: Location) -> Receiver<Option<OpenRequested>> {
    let (send, answer) = mpsc::channel();
    std::thread::spawn(move || send.send(resolve(&location)));
    answer
}

pub fn resolve_with(location: &Location, is_file: impl Fn(&str) -> bool) -> Option<OpenRequested> {
    let parent = |item: &str| {
        let folder = Path::new(item).parent()?;
        Some(folder.to_string_lossy().into_owned())
    };
    let mut select = location.select.clone();
    let path = match &location.path {
        Some(path) if select.is_empty() && is_file(path) => {
            select.push(path.clone());
            parent(path)?
        }
        Some(path) => path.clone(),
        None => parent(select.first()?)?,
    };
    Some(OpenRequested {
        path,
        select,
        new_tab: true,
    })
}

impl From<OpenRequested> for Location {
    fn from(open: OpenRequested) -> Self {
        Self {
            path: Some(open.path),
            select: open.select,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn resolved(path: Option<&str>, select: &[&str]) -> Option<(String, Vec<String>)> {
        let location = Location {
            path: path.map(str::to_owned),
            select: select.iter().map(|&item| item.to_owned()).collect(),
        };
        let open = resolve_with(&location, |path| path.ends_with(".txt"));
        open.map(|open| (open.path, open.select))
    }

    #[test]
    fn a_file_is_shown_selected_in_its_folder() {
        let shown = Some(("D:\\工作".to_owned(), vec!["D:\\工作\\说明.txt".to_owned()]));
        assert_eq!(resolved(Some("D:\\工作\\说明.txt"), &[]), shown);
        assert_eq!(resolved(None, &["D:\\工作\\说明.txt"]), shown);
    }

    #[test]
    fn a_folder_is_opened_and_can_be_selected_itself() {
        assert_eq!(
            resolved(Some("D:\\工作"), &[]),
            Some(("D:\\工作".to_owned(), Vec::new()))
        );
        assert_eq!(
            resolved(None, &["D:\\工作"]),
            Some(("D:\\".to_owned(), vec!["D:\\工作".to_owned()]))
        );
        assert_eq!(resolved(None, &[]), None);
        // A drive is in no folder.
        assert_eq!(resolved(None, &["D:\\"]), None);
    }

    #[test]
    fn a_file_with_a_long_path_is_recognised() {
        let root = std::env::temp_dir().join(format!("goodfiles-long-{}", std::process::id()));
        // Windows takes long paths in this form whatever its settings are.
        let long = format!(
            "\\\\?\\{}",
            root.join("资料".repeat(60)).join("a".repeat(150)).display()
        );
        let file = format!("{long}\\说明.txt");
        std::fs::create_dir_all(&long).unwrap();
        std::fs::write(&file, "").unwrap();
        let location = Location {
            path: Some(file.clone()),
            ..Location::default()
        };
        let open = resolve(&location).unwrap();
        std::fs::remove_dir_all(format!("\\\\?\\{}", root.display())).unwrap();
        assert_eq!((open.path, open.select), (long, vec![file]));
    }
}
