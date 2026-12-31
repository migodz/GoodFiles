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

/// Who calls. An application is known again by the name it gives and by the [`place`] of the
/// program it runs in. From elsewhere it is another application, which the user has to let in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Who {
    pub id: String,
    pub name: String,
    pub program: Option<String>,
    kind: McpClientKind,
}

/// Whether this is the program that MCP applications start, going by its name.
pub fn is_connector(program: &Path) -> bool {
    let stem = program.file_stem().unwrap_or_default();
    stem.eq_ignore_ascii_case(CONNECTOR)
}

/// The path of a program, the same for each of its versions: many applications have a folder
/// for every version, such as `app-1.2.3`, and the user is not to be asked after each update.
/// Everything else in the path has to be the same. Versions have a dot; other numbers can mean
/// something else, such as another edition.
pub fn place(program: &str) -> String {
    // Windows does not tell upper and lower case apart. Only for ASCII, because letters that
    // are the same here may be different ones for Windows.
    let program = program.to_ascii_lowercase();
    // The name of another computer can be its address, which looks like a version.
    if program.starts_with(r"\\") || program.starts_with("//") {
        return program;
    }
    let is_separator = |c| c == '/' || c == '\\';
    let Some(name) = program.rfind(is_separator) else {
        return program;
    };
    let (folders, name) = program.split_at(name);
    let folders = folders.split_inclusive(is_separator);
    folders.map(without_version).collect::<String>() + name
}

/// Puts `*`, which no name can contain, in the place of versions such as `1.2.3` or `v20.1`.
fn without_version(folder: &str) -> String {
    let is_part = |c: char| c.is_ascii_digit() || c == '.';
    let mut out = String::with_capacity(folder.len());
    let mut rest = folder;
    while let Some(start) = rest.find(is_part) {
        let (before, found) = rest.split_at(start);
        let end = found.find(|c| !is_part(c)).unwrap_or(found.len());
        let (number, after) = found.split_at(end);
        out.push_str(before);
        let word = out.strip_suffix('v').unwrap_or(&out);
        let alone =
            !word.ends_with(char::is_alphanumeric) && !after.starts_with(char::is_alphanumeric);
        let is_version = number.contains('.') && number.split('.').all(|part| !part.is_empty());
        out.push_str(if alone && is_version { "*" } else { number });
        rest = after;
    }
    out + rest
}

impl Who {
    /// The programs without a path that ask under one name are one for a refusal: another start
    /// is another process, which could ask again at once.
    pub fn is_refused_with(&self, id: &str) -> bool {
        let name = |id: &str| Some(id.split_once('|')?.1.to_owned());
        let nameless = |id: &str| id.starts_with('#');
        self.id == id || nameless(&self.id) && nameless(id) && name(&self.id) == name(id)
    }

    /// `None` when neither the application nor Windows gives a name.
    pub fn new(caller: &Caller, peer: &Peer) -> Option<Self> {
        let program = match &peer.program {
            Some(program) if !is_connector(program) => Some(program),
            _ => peer.started_by.as_ref(),
        };
        let given = clean(&caller.name).or_else(|| clean(caller.title.as_deref()?));
        let stem = || clean(&program?.file_stem()?.to_string_lossy());
        let given = given.or_else(stem)?;
        let shown = caller.title.as_deref().and_then(clean);
        // As it is, unlike what is shown: names that only look the same are different.
        let exact = |program: &PathBuf| match program.to_str() {
            Some(program) => place(program),
            None => format!("{program:?}"),
        };
        // Nothing tells programs without a path apart but the process, so a permission is for
        // this one alone. No path begins with this sign.
        let place = program.map_or_else(|| format!("#{}", peer.process), exact);
        let given_id = given.to_lowercase();
        let file = stem().unwrap_or_default().to_lowercase();
        Some(Self {
            // No path contains this sign.
            id: format!("{place}|{given_id}"),
            kind: kind(&file, &given_id),
            name: shown.unwrap_or(given),
            program: program.map(|program| visible(&program.to_string_lossy())),
        })
    }

    pub fn client(&self, access: McpAccess, folders: Vec<String>) -> McpClient {
        McpClient {
            id: self.id.clone(),
            name: self.name.clone(),
            kind: self.kind,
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

    /// Forgets programs without a path that have ended, and returns them. Their processes'
    /// numbers belong to others later.
    pub fn forget_ended(&mut self, is_there: impl Fn(&str) -> bool) -> Vec<String> {
        let Some(clients) = &mut self.all else {
            return vec![];
        };
        let has_ended = |client: &mut McpClient| client.program.is_none() && !is_there(&client.id);
        let ended = clients.extract_if(.., has_ended);
        ended.map(|client| client.id).collect()
    }

    fn save(&mut self) -> Result<()> {
        let mut clients = self.all()?.clone();
        // The number of a process belongs to another one later.
        clients.retain(|client| client.program.is_some());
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
        assert_eq!(a.name, "Claude Desktop");
        assert_eq!(a.program.as_deref(), Some("/a/Claude.exe"));
        // Written a little different.
        let b = who("claude", None, connector, "/A/claude.exe").unwrap();
        assert_eq!(a.id, b.id);
        for other in [
            who("Claude", None, connector, "/a/other.exe"),
            who("Claude", None, connector, "/b/Claude.exe"),
            who("Claude", None, connector, "/a/Claude\u{200B}.exe"),
            who("Claude", None, connector, ""),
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

    /// Its parent has ended, for example.
    #[test]
    fn a_program_without_a_path_is_let_in_only_as_long_as_it_runs() {
        let caller = Caller {
            name: "Tool".into(),
            title: None,
            version: None,
        };
        let unknown = |process| {
            let peer = Peer {
                process,
                program: None,
                started_by: None,
            };
            Who::new(&caller, &peer).unwrap()
        };
        assert_eq!(unknown(1), unknown(1));
        assert_ne!(unknown(1).id, unknown(2).id);

        let folder = std::env::temp_dir().join(format!("gf-mcp-clients-{}", std::process::id()));
        let file = folder.join("clients.json");
        let mut clients = Clients::new(file.clone());
        let known = who("Tool", None, "", "/a/tool.exe").unwrap();
        for who in [&known, &unknown(1)] {
            let client = who.client(McpAccess::ReadOnly, vec![]);
            clients.change(|all| all.push(client)).unwrap();
        }
        assert!(clients.find(&unknown(1).id).unwrap().is_some());
        let mut later = Clients::new(file);
        assert!(later.find(&known.id).unwrap().is_some());
        assert_eq!(later.all().unwrap().len(), 1);
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn only_the_version_in_a_path_may_change() {
        for (a, b) in [
            (r"C:\a\app-1.2.3\x.exe", r"c:\A\app-1.10.0\X.exe"),
            (r"C:\a\v20.1.0\x.exe", r"C:\a\v22.0.1\x.exe"),
            (
                r"C:\a\x_1.2.3.0_x64__k\x.exe",
                r"C:\a\x_1.2.4.0_x64__k\x.exe",
            ),
            (
                r"C:\a\k.x-2.1.3-win32\b\x.exe",
                r"C:\a\k.x-2.2.0-win32\b\x.exe",
            ),
            (r"C:\a\241.14494.240\x.exe", r"C:\a\251.1.2\x.exe"),
        ] {
            assert_eq!(place(a), place(b));
        }
        for (a, b) in [
            (r"C:\a\app-1.2.3\x.exe", r"C:\b\app-1.2.3\x.exe"),
            (r"C:\a\app-1.2.3\x.exe", r"C:\a\copy-1.2.3\x.exe"),
            (r"C:\a\app-1.2.3\x.exe", r"C:\a\app-1.2.3\b\x.exe"),
            (r"C:\a\app-1.2.3\x.exe", r"C:\a\app\x.exe"),
            (r"C:\a\app-1.2.3\x.exe", r"C:\a\app-.\x.exe"),
            (r"C:\a\app-1.2.3\x.exe", r"C:\a\app-1..3\x.exe"),
            (r"C:\a\app-1.2.3\x.exe", r"C:\a\app-1.2.3beta\x.exe"),
            (r"C:\a\1.2.3\x.exe", r"C:\a\a1.2.3\x.exe"),
            (r"C:\a\2024\x.exe", r"C:\a\2025\x.exe"),
            (r"C:\a\x-1.2.exe", r"C:\a\x-1.3.exe"),
            (r"D:\x.exe", r"C:\x.exe"),
            (r"\\192.168.1.5\a\x.exe", r"\\192.168.1.6\a\x.exe"),
            // Another letter for Windows, though Rust has the same small one for both.
            ("C:\\kiro\\x.exe", "C:\\\u{212A}iro\\x.exe"),
        ] {
            assert_ne!(place(a), place(b));
        }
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
