use std::ffi::OsString;
use std::path::PathBuf;

/// Command line: `goodfiles [--page <address>] [<folder>]`.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Args {
    pub folder: Option<PathBuf>,
    /// Loads the interface from here instead of the installed files. Development builds only:
    /// the page can use every command.
    pub page: Option<String>,
}

impl Args {
    pub fn from_env() -> Self {
        Self::parse(std::env::args_os().skip(1))
    }

    fn parse(args: impl IntoIterator<Item = OsString>) -> Self {
        let mut parsed = Self::default();
        let mut args = args.into_iter();
        while let Some(arg) = args.next() {
            if arg == "--page" {
                let page = args.next().and_then(|page| page.into_string().ok());
                parsed.page = page.filter(|_| cfg!(debug_assertions));
            } else {
                parsed.folder = Some(arg.into());
            }
        }
        parsed
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_folder_and_the_page_are_read_in_any_order() {
        let expected = Args {
            folder: Some("D:\\工作".into()),
            page: Some("http://localhost:5173".into()),
        };
        let address = "http://localhost:5173";
        for args in [
            ["--page", address, "D:\\工作"],
            ["D:\\工作", "--page", address],
        ] {
            assert_eq!(Args::parse(args.map(Into::into)), expected);
        }
        assert_eq!(Args::parse(["--page".into()]), Args::default());
    }
}
