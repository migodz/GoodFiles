//! Turns the paths of an archive into names that are safe to create.

use crate::names;
use gf_contracts::{ErrorCode, ErrorInfo};
use gf_runtime::Result;

/// Deeper than any real folder tree.
const DEEPEST: usize = 256;

#[derive(Debug, PartialEq, Eq)]
pub struct Part {
    pub name: String,
    /// The archive has a different name, which Windows does not accept.
    pub changed: bool,
}

/// Both separators count, because some programs write `\` into ZIP archives.
fn split(path: &str) -> impl Iterator<Item = &str> {
    path.split(['/', '\\'])
        .filter(|part| !part.is_empty() && *part != ".")
}

/// The path as it is listed and selected: `./a//b/` is `a/b`. Paths that lead elsewhere stay
/// recognizable.
pub fn plain(path: &str) -> String {
    let root = if path.starts_with(['/', '\\']) {
        "/"
    } else {
        ""
    };
    root.to_owned() + &split(path).collect::<Vec<_>>().join("/")
}

/// Refuses a path that leads out of the target folder. Characters and names that Windows does
/// not accept are replaced: `a:b?.txt` becomes `a_b_.txt`, which also rules out writing to an
/// alternate data stream, and `aux.txt` becomes `_aux.txt`.
pub fn parts(path: &str) -> Result<Vec<Part>> {
    let refused = || Err(ErrorInfo::new(ErrorCode::InvalidName));
    if path.starts_with(['/', '\\']) {
        return refused();
    }
    let mut parts = Vec::new();
    for part in split(path) {
        let drive = matches!(part.as_bytes(), [letter, b':', ..] if letter.is_ascii_alphabetic());
        if part == ".." || (parts.is_empty() && drive) {
            return refused();
        }
        if parts.len() == DEEPEST {
            return Err(ErrorCode::PathTooLong.into());
        }
        parts.push(accepted(part)?);
    }
    Ok(parts)
}

fn accepted(name: &str) -> Result<Part> {
    if names::check(name).is_ok() {
        return Ok(Part {
            name: name.to_owned(),
            changed: false,
        });
    }
    let invalid = |c: char| c < ' ' || r#"<>:"/\|?*"#.contains(c);
    let mut fixed = name.replace(invalid, "_");
    if fixed.ends_with([' ', '.']) {
        fixed.pop();
        fixed.push('_');
    }
    if names::check(&fixed).is_err_and(|error| error.code == ErrorCode::InvalidName) {
        // The name of a device.
        fixed.insert(0, '_');
    }
    names::check(&fixed)?;
    Ok(Part {
        name: fixed,
        changed: true,
    })
}
