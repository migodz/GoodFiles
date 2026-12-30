//! The command line, which winget and Windows use too.

use std::ffi::OsString;
use std::path::PathBuf;

#[derive(Debug, Default, PartialEq)]
pub struct Arguments {
    /// Shows no window; the exit code tells the result.
    pub silent: bool,
    /// Where to install.
    pub folder: Option<PathBuf>,
    pub no_desktop_shortcut: bool,
    /// When uninstalling, deletes settings and data too.
    pub delete_data: bool,
    /// Instead of the language of Windows.
    pub language: Option<String>,
    #[cfg(debug_assertions)]
    pub test: Test,
}

/// Shows the window without installing anything.
#[cfg(debug_assertions)]
#[derive(Debug, Default, PartialEq)]
pub struct Test {
    /// Name of a state in simulate.rs.
    pub simulate: Option<String>,
    /// `light`, `dark` or `contrast`.
    pub theme: Option<String>,
    pub scale: Option<f32>,
    /// Writes pictures into this folder, of every state or the one of `simulate`, in every
    /// language, theme and scale that is not given.
    pub render: Option<PathBuf>,
}

impl Arguments {
    /// `None` when an argument is not known or lacks its value.
    pub fn parse(arguments: impl IntoIterator<Item = OsString>) -> Option<Self> {
        let mut this = Self::default();
        let mut rest = arguments.into_iter();
        while let Some(argument) = rest.next() {
            let mut value = || rest.next().filter(|value| !value.is_empty());
            match argument.to_str()? {
                "--silent" => this.silent = true,
                "--folder" => this.folder = Some(value()?.into()),
                "--no-desktop-shortcut" => this.no_desktop_shortcut = true,
                "--delete-data" => this.delete_data = true,
                "--language" => this.language = Some(value()?.into_string().ok()?),
                #[cfg(debug_assertions)]
                "--simulate" => this.test.simulate = Some(value()?.into_string().ok()?),
                #[cfg(debug_assertions)]
                "--theme" => this.test.theme = Some(value()?.into_string().ok()?),
                #[cfg(debug_assertions)]
                "--scale" => this.test.scale = Some(value()?.to_str()?.parse().ok()?),
                #[cfg(debug_assertions)]
                "--render" => this.test.render = Some(value()?.into()),
                _ => return None,
            }
        }
        Some(this)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(line: &str) -> Option<Arguments> {
        Arguments::parse(line.split_whitespace().map(OsString::from))
    }

    #[test]
    fn known_arguments_are_understood_and_others_refused() {
        assert_eq!(parse(""), Some(Arguments::default()));
        let all = "--silent --folder D:\\Tools --no-desktop-shortcut --delete-data --language en";
        assert_eq!(
            parse(all),
            Some(Arguments {
                silent: true,
                folder: Some("D:\\Tools".into()),
                no_desktop_shortcut: true,
                delete_data: true,
                language: Some("en".to_owned()),
                ..Default::default()
            })
        );
        for wrong in ["--quiet", "--folder", "D:\\Tools", "--silent=1"] {
            assert_eq!(parse(wrong), None, "{wrong}");
        }
    }
}
