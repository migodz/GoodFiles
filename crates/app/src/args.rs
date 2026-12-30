use serde::{Deserialize, Serialize};
use std::ffi::OsString;
use std::path::Path;

/// Command line:
/// `goodfiles [--new-window] [--background] [--select <item>] [--page <address>] [<path>…]`,
/// `goodfiles --quit`, or `goodfiles --remove-integration`.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Args {
    pub request: Request,
    /// Takes back what the application has registered in Windows, for the uninstaller.
    pub remove_integration: bool,
    /// Loads the interface from here instead of the installed files. Development builds only:
    /// the page can use every command.
    pub page: Option<String>,
}

/// What a start asks for. The copy that runs already gets it from later ones.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Request {
    pub locations: Vec<Location>,
    /// Not in a tab of a window that is open.
    pub new_window: bool,
    /// Only prepare a window, so that the next start shows it at once.
    pub background: bool,
    /// End the copy that runs, after it has stored what is open.
    pub quit: bool,
}

/// What one tab shows. Whether the path is a file is found out later, because that can take long.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Location {
    /// A folder to show, or a file to select in its folder. Without it, the folder that contains
    /// the first item of `select`.
    pub path: Option<String>,
    pub select: Vec<String>,
}

impl Args {
    pub fn from_env() -> Self {
        Self::parse(std::env::args_os().skip(1), absolute)
    }

    fn parse(args: impl IntoIterator<Item = OsString>, absolute: impl Fn(&str) -> String) -> Self {
        let mut parsed = Self::default();
        let request = &mut parsed.request;
        let (mut paths, mut select) = (Vec::new(), Vec::new());
        let add = |to: &mut Vec<String>, path: &str| {
            let path = unquoted(path);
            if !path.is_empty() {
                to.push(absolute(&path));
            }
        };
        let mut args = args.into_iter();
        while let Some(arg) = args.next() {
            let text = arg.to_string_lossy();
            let mut next = || Some(args.next()?.to_string_lossy().into_owned());
            // As File Explorer takes it, so that programs which know only that work as well.
            if let Some(item) = after("/select", &text) {
                let item = item.trim_start_matches(',').to_owned();
                let item = if item.is_empty() { next() } else { Some(item) };
                add(&mut select, item.as_deref().unwrap_or_default());
                continue;
            }
            match &*text {
                "--page" => parsed.page = next().filter(|_| cfg!(debug_assertions)),
                "--select" => add(&mut select, next().as_deref().unwrap_or_default()),
                "--new-window" => request.new_window = true,
                "--background" => request.background = true,
                "--quit" => request.quit = true,
                "--remove-integration" => parsed.remove_integration = true,
                // Windows adds it when it starts the application for a click on a notification,
                // which arrives in another way and shows a window itself.
                other if other.eq_ignore_ascii_case("-embedding") => request.background = true,
                // Of a later version, or for File Explorer. No path of Windows begins like this.
                other if other.starts_with("--") || other.starts_with('/') => {}
                path => add(&mut paths, path),
            }
        }
        let mut paths = paths.into_iter();
        if !select.is_empty() {
            let path = paths.next();
            request.locations.push(Location { path, select });
        }
        request.locations.extend(paths.map(|path| Location {
            path: Some(path),
            select: Vec::new(),
        }));
        parsed
    }
}

/// The rest of a switch such as `/select,D:\a`, or nothing when it is another one.
fn after<'a>(switch: &str, text: &'a str) -> Option<&'a str> {
    let start = text.get(..switch.len())?;
    let rest = &text[switch.len()..];
    let whole = rest.is_empty() || rest.starts_with(',');
    (whole && start.eq_ignore_ascii_case(switch)).then_some(rest)
}

/// In `"D:\"` the backslash escapes the quotation mark, so the mark arrives as part of the path.
fn unquoted(path: &str) -> String {
    let mut path = path.trim_matches('"').to_owned();
    if path.len() == 2 && path.ends_with(':') {
        path.push('\\');
    }
    path
}

/// The copy that runs has another working folder. Reads nothing from the disk.
fn absolute(path: &str) -> String {
    // Locations of Windows, the home folder and variables are not relative.
    if path.starts_with(['~', '%', ':'])
        || path
            .get(..6)
            .is_some_and(|p| p.eq_ignore_ascii_case("shell:"))
    {
        return path.to_owned();
    }
    std::path::absolute(Path::new(path)).map_or_else(
        |_| path.to_owned(),
        |path| path.to_string_lossy().into_owned(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(args: &[&str]) -> Args {
        Args::parse(args.iter().map(Into::into), str::to_owned)
    }

    fn folder(path: &str) -> Location {
        Location {
            path: Some(path.into()),
            select: Vec::new(),
        }
    }

    #[test]
    fn a_folder_and_the_page_are_read_in_any_order() {
        let address = "http://localhost:5173";
        let expected = Args {
            request: Request {
                locations: vec![folder("D:\\工作")],
                ..Request::default()
            },
            page: Some(address.into()),
            ..Args::default()
        };
        assert_eq!(parse(&["--page", address, "D:\\工作"]), expected);
        assert_eq!(parse(&["D:\\工作", "--page", address]), expected);
        assert_eq!(parse(&["--page"]), Args::default());
    }

    #[test]
    fn items_are_selected_with_our_syntax_and_that_of_file_explorer() {
        for args in [
            &["--select", "D:\\工作\\a, b.txt"] as &[&str],
            &["/select,D:\\工作\\a, b.txt"],
            &["/SELECT,\"D:\\工作\\a, b.txt\""],
            &["/select,", "D:\\工作\\a, b.txt"],
            &["/select", "D:\\工作\\a, b.txt"],
        ] {
            let expected = Location {
                path: None,
                select: vec!["D:\\工作\\a, b.txt".into()],
            };
            assert_eq!(parse(args).request.locations, [expected]);
        }
        for args in [&["--select"] as &[&str], &["/select,"]] {
            assert_eq!(parse(args).request, Request::default());
        }
    }

    #[test]
    fn every_path_is_opened() {
        let locations = parse(&["D:\\a", "--new-window", "D:\\b", ""])
            .request
            .locations;
        assert_eq!(locations, [folder("D:\\a"), folder("D:\\b")]);
        let locations = parse(&["D:\\a", "D:\\b", "--select", "D:\\a\\c"])
            .request
            .locations;
        let first = Location {
            select: vec!["D:\\a\\c".into()],
            ..folder("D:\\a")
        };
        assert_eq!(locations, [first, folder("D:\\b")]);
    }

    #[test]
    fn a_quoted_drive_keeps_no_quotation_mark() {
        assert_eq!(parse(&["D:\""]).request.locations, [folder("D:\\")]);
    }

    #[test]
    fn switches_are_not_paths() {
        let request = parse(&["--new-window", "--background", "--quit"]).request;
        assert!(request.new_window && request.background && request.quit);
        assert!(request.locations.is_empty());
        assert!(parse(&["--remove-integration"]).remove_integration);
        // Unknown ones, and one with a character across the end of a known one.
        let unknown = ["--help", "--new-windows", "/n,D:\\a", "/e", "/selec工"];
        assert_eq!(parse(&unknown).request, Request::default());
        // Windows starts the application for a notification.
        assert_eq!(parse(&["-Embedding"]), parse(&["--background"]));
    }

    #[cfg(windows)]
    #[test]
    fn relative_paths_are_completed_and_locations_stay() {
        let here = std::env::current_dir().unwrap().join("a");
        assert_eq!(absolute("a"), here.to_str().unwrap());
        for path in [
            "shell:Downloads",
            "::{20D04FE0-3AEA-1069-A2D8-08002B30309D}",
            "~",
            "%TEMP%",
        ] {
            assert_eq!(absolute(path), path);
        }
        assert_eq!(absolute("\\\\server\\share"), "\\\\server\\share");
    }
}
