//! The applications that the user let in, in one JSON file.

use gf_contracts::mcp::{McpAccess, McpClient, McpClientKind};
use gf_contracts::{ErrorInfo, TimestampMs};
use gf_mcp_server::pipe::Peer;
use gf_mcp_server::wire::Caller;
use gf_runtime::Result;
use serde::{Deserialize, Serialize};
use std::fs;
use std::io::{ErrorKind, Write};
use std::path::{Path, PathBuf};

/// The program of a connection that the application starts itself.
const CONNECTOR: &str = "goodfiles-mcp";

const LONGEST_NAME: usize = 60;

/// Who calls. An application is known again by the name it gives and by the program it runs
/// in; whoever takes both names is taken for it. The folder of the program does not count, not
/// even when others can write there, because updates of many applications change it. Requests
/// show the program that really asks.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Who {
    pub id: String,
    pub name: String,
    pub program: Option<String>,
}

impl Who {
    /// `None` when neither the application nor Windows gives a name.
    pub fn new(caller: &Caller, peer: &Peer) -> Option<Self> {
        let connector = |program: &Path| {
            let stem = program.file_stem().unwrap_or_default().to_string_lossy();
            stem.eq_ignore_ascii_case(CONNECTOR)
        };
        let program = match &peer.program {
            Some(program) if !connector(program) => Some(program),
            _ => peer.started_by.as_ref(),
        };
        let file = |program: &PathBuf| clean(&program.file_name()?.to_string_lossy());
        let file = program.and_then(file).unwrap_or_default();
        let given = clean(&caller.name).or_else(|| clean(caller.title.as_deref()?));
        let stem = || clean(&program?.file_stem()?.to_string_lossy());
        let given = given.or_else(stem)?;
        let shown = caller.title.as_deref().and_then(clean);
        Some(Self {
            // No file name contains a slash.
            id: format!("{}/{}", file.to_lowercase(), given.to_lowercase()),
            name: shown.unwrap_or(given),
            program: program.map(|program| visible(&program.to_string_lossy())),
        })
    }

    pub fn client(&self, access: McpAccess, folders: Vec<String>) -> McpClient {
        let (file, name) = self.id.split_once('/').unwrap_or_default();
        McpClient {
            id: self.id.clone(),
            name: self.name.clone(),
            kind: kind(file, name),
            program: self.program.clone(),
            access,
            folders,
            last_used_ms: None,
        }
    }
}

fn kind(file: &str, name: &str) -> McpClientKind {
    const PROGRAMS: [&str; 21] = [
        "clion64",
        "code",
        "code - insiders",
        "codium",
        "cursor",
        "devenv",
        "goland64",
        "idea64",
        "kiro",
        "phpstorm64",
        "pycharm64",
        "rider64",
        "rubymine64",
        "rustrover64",
        "sublime_text",
        "trae",
        "vscodium",
        "webstorm64",
        "windsurf",
        "zed",
        "nvim",
    ];
    const NAMES: [&str; 8] = [
        "cursor",
        "jetbrains",
        "visual studio",
        "vscode",
        "vscodium",
        "windsurf",
        "zed",
        "kiro",
    ];
    let file = file.strip_suffix(".exe").unwrap_or(file);
    if PROGRAMS.contains(&file) || NAMES.iter().any(|editor| name.starts_with(editor)) {
        McpClientKind::CodeEditor
    } else {
        McpClientKind::Other
    }
}

/// Characters that change how the text around them looks, or that nobody sees.
pub fn is_deceptive(c: char) -> bool {
    c.is_control()
        || matches!(c,
            '\u{AD}' | '\u{34F}' | '\u{61C}' | '\u{115F}' | '\u{1160}' | '\u{17B4}' | '\u{17B5}' | '\u{180B}'..='\u{180F}' | '\u{200B}'..='\u{200F}'
            | '\u{2028}'..='\u{202E}' | '\u{2060}'..='\u{206F}' | '\u{2800}' | '\u{3164}' | '\u{FE00}'..='\u{FE0F}' | '\u{FEFF}'
            | '\u{FFA0}' | '\u{FFF9}'..='\u{FFFB}' | '\u{E0000}'..='\u{E0FFF}')
}

fn visible(text: &str) -> String {
    text.chars().filter(|c| !is_deceptive(*c)).collect()
}

/// A name that cannot pretend to be more than a name: one short line.
fn clean(text: &str) -> Option<String> {
    let words: Vec<_> = text
        .split(|c: char| c.is_whitespace() || is_deceptive(c))
        .filter(|word| !word.is_empty())
        .collect();
    let name: String = words.join(" ").chars().take(LONGEST_NAME).collect();
    let name = name.trim_end();
    (!name.is_empty()).then(|| name.to_owned())
}

#[derive(Serialize, Deserialize)]
struct Stored {
    clients: Vec<McpClient>,
}

pub struct Clients {
    file: PathBuf,
    /// `None` until it was read. Nothing is written before that, so that a file that cannot be
    /// read now is not lost.
    all: Option<Vec<McpClient>>,
    /// Times that are not in the file yet.
    unsaved: bool,
}

impl Clients {
    pub fn new(file: PathBuf) -> Self {
        Self {
            file,
            all: None,
            unsaved: false,
        }
    }

    pub fn all(&mut self) -> Result<&mut Vec<McpClient>> {
        if self.all.is_none() {
            self.all = Some(self.read()?);
        }
        Ok(self.all.get_or_insert_default())
    }

    fn read(&self) -> Result<Vec<McpClient>> {
        let bytes = match fs::read(&self.file) {
            Ok(bytes) => bytes,
            Err(error) if error.kind() == ErrorKind::NotFound => return Ok(vec![]),
            Err(error) => return Err(ErrorInfo::from_io(&error)),
        };
        match serde_json::from_slice::<Stored>(&bytes) {
            Ok(stored) => Ok(stored.clients),
            // Nobody has access any more. The user lets the applications in again.
            Err(_) => {
                fs::rename(&self.file, self.file.with_extension("damaged.json"))
                    .map_err(|error| ErrorInfo::from_io(&error))?;
                Ok(vec![])
            }
        }
    }

    pub fn find(&mut self, id: &str) -> Result<Option<&mut McpClient>> {
        Ok(self.all()?.iter_mut().find(|client| client.id == id))
    }

    /// Changes nothing when the file cannot be written.
    pub fn change<T>(&mut self, edit: impl FnOnce(&mut Vec<McpClient>) -> T) -> Result<T> {
        let before = self.all()?.clone();
        let result = edit(self.all()?);
        if let Err(error) = self.save() {
            self.all = Some(before);
            return Err(error);
        }
        Ok(result)
    }

    pub fn used(&mut self, id: &str, program: Option<String>, now: TimestampMs) {
        if let Ok(Some(client)) = self.find(id) {
            client.program = program;
            client.last_used_ms = Some(now);
            self.unsaved = true;
        }
    }

    pub fn save_times(&mut self) {
        if self.unsaved {
            // Only times are lost.
            let _ = self.save();
        }
    }

    fn save(&mut self) -> Result<()> {
        let clients = self.all()?.clone();
        let bytes = serde_json::to_vec_pretty(&Stored { clients })
            .map_err(|_| gf_contracts::ErrorCode::Internal)?;
        let new = self.file.with_extension("new.json");
        let write = || {
            if let Some(folder) = self.file.parent() {
                fs::create_dir_all(folder)?;
            }
            let mut file = fs::File::create(&new)?;
            file.write_all(&bytes)?;
            file.sync_all()?;
            drop(file);
            fs::rename(&new, &self.file)
        };
        write().map_err(|error| ErrorInfo::from_io(&error))?;
        self.unsaved = false;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn who(name: &str, title: Option<&str>, program: &str, parent: &str) -> Option<Who> {
        let caller = Caller {
            name: name.into(),
            title: title.map(Into::into),
            version: None,
        };
        let path = |text: &str| (!text.is_empty()).then(|| PathBuf::from(text));
        let peer = Peer {
            process: 1,
            program: path(program),
            started_by: path(parent),
        };
        Who::new(&caller, &peer)
    }

    #[test]
    fn applications_are_told_apart_by_name_and_program() {
        let connector = "/apps/goodfiles-mcp.exe";
        let a = who("Claude", Some("Claude Desktop"), connector, "/a/Claude.exe").unwrap();
        assert_eq!(a.id, "claude.exe/claude");
        assert_eq!(a.name, "Claude Desktop");
        assert_eq!(a.program.as_deref(), Some("/a/Claude.exe"));
        // An update moved it, and it calls itself a little different.
        let b = who("claude", None, connector, "/b/claude.exe").unwrap();
        assert_eq!(a.id, b.id);
        for other in [
            who("Claude", None, connector, "/a/other.exe"),
            who("Other", None, connector, "/a/Claude.exe"),
            // It talks to the application without the connector.
            who("Claude", None, "/a/script.exe", "/a/Claude.exe"),
        ] {
            assert_ne!(other.unwrap().id, a.id);
        }
        assert_eq!(
            who("", None, connector, "/a/node.exe").unwrap().name,
            "node"
        );
        assert_eq!(who("\u{200B}", None, connector, ""), None);
    }

    #[test]
    fn a_name_is_one_short_visible_line() {
        let name = |text: &str| who(text, None, "", "").unwrap().name;
        assert_eq!(
            name("  GoodFiles\n\n\"wants\u{202E} to\tdelete "),
            "GoodFiles \"wants to delete"
        );
        assert_eq!(name("a\u{2800}\u{3000}b\u{34F}\u{FE0F}\u{A0}"), "a b");
        assert_eq!(name(&"长".repeat(500)).chars().count(), LONGEST_NAME);
    }

    #[test]
    fn editors_have_their_own_kind() {
        let kind = |name, program| {
            who(name, None, "", program)
                .unwrap()
                .client(McpAccess::ReadOnly, vec![])
                .kind
        };
        assert_eq!(kind("x", "/a/Code.exe"), McpClientKind::CodeEditor);
        assert_eq!(
            kind("Visual Studio Code", "/a/node.exe"),
            McpClientKind::CodeEditor
        );
        assert_eq!(kind("claude", "/a/claude.exe"), McpClientKind::Other);
    }
}
