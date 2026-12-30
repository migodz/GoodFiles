use serde::{Deserialize, Serialize};
use ts_rs::TS;

/// Milliseconds since 1970-01-01T00:00:00Z.
pub type TimestampMs = i64;

/// The empty parameter or result object.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct Empty {}

/// Why a command failed. The interface turns the code into a localised message that states
/// the reason and the next step.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct ErrorInfo {
    pub code: ErrorCode,
    /// The path the failure is about, when there is one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub path: Option<String>,
    /// Windows error code as HRESULT, such as 0x80070005; shown behind "copy details".
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub os_code: Option<u32>,
}

impl ErrorInfo {
    pub fn new(code: ErrorCode) -> Self {
        Self {
            code,
            path: None,
            os_code: None,
        }
    }

    /// Classifies a failed file system call.
    pub fn from_io(error: &std::io::Error) -> Self {
        let os_code = error.raw_os_error().filter(|_| cfg!(windows)).map(hresult);
        Self {
            code: os_code
                .and_then(win32)
                .map_or_else(|| of_kind(error.kind()), of_win32),
            path: None,
            os_code,
        }
    }

    pub fn at(mut self, path: impl Into<String>) -> Self {
        self.path = Some(path.into());
        self
    }
}

/// Win32 functions report plain numbers, COM functions an HRESULT that may contain one.
fn hresult(code: i32) -> u32 {
    let code = code.cast_unsigned();
    if code <= 0xFFFF {
        0x8007_0000 | code
    } else {
        code
    }
}

fn win32(hresult: u32) -> Option<u32> {
    (hresult >> 16 == 0x8007).then_some(hresult & 0xFFFF)
}

fn of_win32(code: u32) -> ErrorCode {
    match code {
        19 => ErrorCode::ReadOnly,
        32 | 33 => ErrorCode::InUse,
        // Drive not ready; network path, name or connection gone, or no answer in time.
        21 | 53 | 64 | 67 | 121 | 1231 => ErrorCode::Offline,
        206 => ErrorCode::PathTooLong,
        267 => ErrorCode::NotAFolder,
        _ => of_kind(std::io::Error::from_raw_os_error(code.cast_signed()).kind()),
    }
}

fn of_kind(kind: std::io::ErrorKind) -> ErrorCode {
    use std::io::ErrorKind as Kind;
    match kind {
        Kind::NotFound => ErrorCode::NotFound,
        Kind::NotADirectory => ErrorCode::NotAFolder,
        Kind::PermissionDenied => ErrorCode::AccessDenied,
        Kind::AlreadyExists => ErrorCode::AlreadyExists,
        Kind::InvalidFilename | Kind::InvalidInput => ErrorCode::InvalidName,
        Kind::StorageFull => ErrorCode::DiskFull,
        Kind::ReadOnlyFilesystem => ErrorCode::ReadOnly,
        Kind::ResourceBusy => ErrorCode::InUse,
        Kind::HostUnreachable | Kind::NetworkUnreachable | Kind::NetworkDown => ErrorCode::Offline,
        _ => ErrorCode::Internal,
    }
}

impl From<ErrorCode> for ErrorInfo {
    fn from(code: ErrorCode) -> Self {
        Self::new(code)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum ErrorCode {
    /// The parameters do not match the contract.
    InvalidRequest,
    UnknownCommand,
    /// The feature is turned off or absent in this build.
    Unavailable,
    Cancelled,
    Internal,
    NotFound,
    /// A folder was expected and the path is a file.
    NotAFolder,
    AccessDenied,
    AlreadyExists,
    /// Another application has the file open.
    InUse,
    InvalidName,
    PathTooLong,
    DiskFull,
    ReadOnly,
    /// A network or removable location cannot be reached.
    Offline,
    /// The contents are in the cloud only, and the request does not download them.
    OnlyInCloud,
    Unsupported,
    Corrupt,
    TooLarge,
    /// A network service rejected the credentials.
    Unauthorized,
    /// The archive or document is encrypted, and the password is missing or wrong.
    PasswordRequired,
    /// A copy differs from the original and was removed.
    VerificationFailed,
    /// The location has no recycle bin, or the item does not fit into it.
    NoRecycleBin,
    /// The file was changed since the user last saw it, or since the operation that should be
    /// undone. It stays as it is.
    Changed,
    /// A later operation concerns the same files, so this one cannot be undone alone.
    Superseded,
    RateLimited,
    Network,
    /// The model that is chosen for AI is not installed or not set up.
    ModelMissing,
    /// Another model was chosen since the user was asked. The interface asks again.
    ModelChanged,
    /// The model cannot see pictures or cannot hear.
    ModelUnsupported,
    /// The proposed changes were carried out already, or they are too old.
    PlanExpired,
    /// Not enough memory to start the local model.
    OutOfMemory,
    /// The account at a network service has no credit left.
    QuotaExceeded,
    /// The user has to allow what the request would read.
    ConsentRequired,
    /// The settings do not allow AI to read what the request needs.
    NotAllowed,
    /// The user excluded the folder from the search, which also closes it to AI and to other
    /// applications.
    Excluded,
}

/// Points at a file or folder. Paths are written as [`crate::path`] says.
///
/// Prefer `entry` for items that come from an open listing: it also works for names that
/// cannot be represented as Unicode text. An entry number belongs to one name for as long as
/// the listing is open: refreshing keeps it, and the number of a removed item is not used
/// again, so a command can never reach a different file than the one on screen.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize, TS)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum ItemRef {
    Path { path: String },
    Entry { listing: ListingId, entry: u32 },
}

/// Text that logs and error messages never show.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(type = "string")]
pub struct Secret(pub String);

impl std::fmt::Debug for Secret {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Secret(…)")
    }
}

/// An open, sorted and filtered folder view.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize, TS)]
pub struct ListingId(pub u32);

/// A long-running piece of work that reports progress and can be cancelled.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize, TS)]
pub struct TaskId(pub u32);

/// Broad file type. Decides the icon, the preview and the default layout.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[repr(u8)]
pub enum FileKind {
    Folder = 0,
    Other = 1,
    Image = 2,
    Video = 3,
    Audio = 4,
    Document = 5,
    Spreadsheet = 6,
    Presentation = 7,
    Pdf = 8,
    Text = 9,
    Code = 10,
    Archive = 11,
    Font = 12,
    Design = 13,
    Application = 14,
    Shortcut = 15,
}

impl FileKind {
    /// Kind of a file by its extension, without the dot and in any letter case.
    pub fn of_extension(extension: &str) -> Self {
        let mut lower = [0; 16];
        let Some(lower) = lower.get_mut(..extension.len()) else {
            return Self::Other;
        };
        lower.copy_from_slice(extension.as_bytes());
        lower.make_ascii_lowercase();
        match &*lower {
            b"jpg" | b"jpeg" | b"png" | b"gif" | b"webp" | b"bmp" | b"tif" | b"tiff" | b"heic"
            | b"heif" | b"avif" | b"jxl" | b"ico" | b"svg" | b"dng" | b"cr2" | b"cr3" | b"nef"
            | b"arw" | b"raf" | b"orf" | b"rw2" => Self::Image,
            b"mp4" | b"mov" | b"mkv" | b"avi" | b"wmv" | b"webm" | b"m4v" | b"mpg" | b"mpeg"
            | b"m2ts" | b"flv" | b"3gp" => Self::Video,
            b"mp3" | b"m4a" | b"wav" | b"flac" | b"aac" | b"ogg" | b"opus" | b"wma" | b"aiff"
            | b"mid" => Self::Audio,
            b"doc" | b"docx" | b"odt" | b"rtf" | b"wps" | b"pages" | b"epub" => Self::Document,
            b"xls" | b"xlsx" | b"xlsm" | b"ods" | b"csv" | b"tsv" | b"et" | b"numbers" => {
                Self::Spreadsheet
            }
            b"ppt" | b"pptx" | b"pps" | b"ppsx" | b"odp" | b"dps" | b"key" => Self::Presentation,
            b"pdf" | b"xps" => Self::Pdf,
            b"txt" | b"md" | b"markdown" | b"log" | b"nfo" | b"srt" => Self::Text,
            b"rs" | b"c" | b"h" | b"cpp" | b"hpp" | b"cs" | b"java" | b"kt" | b"go" | b"py"
            | b"rb" | b"php" | b"swift" | b"js" | b"mjs" | b"cjs" | b"ts" | b"tsx" | b"jsx"
            | b"vue" | b"html" | b"htm" | b"css" | b"scss" | b"json" | b"jsonc" | b"xml"
            | b"yml" | b"yaml" | b"toml" | b"ini" | b"cfg" | b"conf" | b"sql" | b"sh" | b"ps1"
            | b"bat" | b"cmd" | b"lua" | b"r" => Self::Code,
            b"zip" | b"7z" | b"rar" | b"tar" | b"gz" | b"tgz" | b"bz2" | b"xz" | b"zst"
            | b"iso" | b"cab" => Self::Archive,
            b"ttf" | b"otf" | b"ttc" | b"woff" | b"woff2" => Self::Font,
            b"psd" | b"psb" | b"ai" | b"indd" | b"idml" | b"eps" | b"fig" | b"sketch" | b"xd"
            | b"afdesign" | b"afphoto" | b"afpub" | b"cdr" | b"dwg" | b"dxf" | b"blend" => {
                Self::Design
            }
            b"exe" | b"msi" | b"msix" | b"appx" | b"com" | b"scr" => Self::Application,
            b"lnk" | b"url" => Self::Shortcut,
            _ => Self::Other,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn windows_errors_become_codes_with_the_next_step() {
        for (windows, code) in [
            (32, ErrorCode::InUse),
            (121, ErrorCode::Offline),
            (267, ErrorCode::NotAFolder),
        ] {
            assert_eq!(of_win32(windows), code);
        }
        let denied = 0x8007_0005;
        assert_eq!(hresult(5), denied);
        assert_eq!(hresult(denied.cast_signed()), denied);
        assert_eq!(win32(denied), Some(5));
        // An error of COM itself holds no Win32 number.
        assert_eq!(win32(0x8000_4005), None);
    }

    #[cfg(windows)]
    #[test]
    fn the_system_code_is_an_hresult() {
        for raw in [112, 0x8007_0070_u32.cast_signed()] {
            let info = ErrorInfo::from_io(&std::io::Error::from_raw_os_error(raw));
            assert_eq!(info.code, ErrorCode::DiskFull);
            assert_eq!(info.os_code, Some(0x8007_0070));
        }
    }

    #[test]
    fn secrets_travel_as_text_but_are_never_printed() {
        let secret: Secret = serde_json::from_str("\"pass\"").unwrap();
        assert_eq!(serde_json::to_string(&secret).unwrap(), "\"pass\"");
        assert!(!format!("{secret:?}").contains("pass"));
    }
}
