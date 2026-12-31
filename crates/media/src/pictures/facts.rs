//! What is known about a file without looking at its pixels.

use gf_contracts::ErrorCode;
use serde::{Deserialize, Serialize};
use std::fs::Metadata;
use std::time::UNIX_EPOCH;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum State {
    /// Not known now, for example because the location does not answer. Never stored.
    Unknown,
    /// Has a picture, which is decoded in the separate process.
    Picture,
    /// WebView2 shows the file itself at every size, such as a drawing.
    Itself,
    /// Has no picture that this computer can show.
    Nothing,
    /// Decoding fails, crashes or hangs.
    Damaged,
    /// The contents are elsewhere, such as in the cloud, but a small picture is at hand. Says
    /// nothing about the file once its contents are here.
    Thumbnail,
}

impl State {
    const ALL: [Self; 6] = [
        Self::Unknown,
        Self::Picture,
        Self::Itself,
        Self::Nothing,
        Self::Damaged,
        Self::Thumbnail,
    ];

    pub fn number(self) -> i64 {
        self as i64
    }

    pub fn from_number(number: i64) -> Option<Self> {
        Self::ALL.get(usize::try_from(number).ok()?).copied()
    }

    /// What a failure says about the file. Only some of them stay until the file changes.
    pub fn after(error: ErrorCode) -> Self {
        match error {
            ErrorCode::Unsupported => Self::Nothing,
            // `Internal` is a panic in the separate process.
            ErrorCode::Corrupt
            | ErrorCode::TooLarge
            | ErrorCode::PasswordRequired
            | ErrorCode::Internal => Self::Damaged,
            _ => Self::Unknown,
        }
    }

    pub fn can_be_shown(self) -> bool {
        matches!(
            self,
            Self::Unknown | Self::Picture | Self::Itself | Self::Thumbnail
        )
    }
}

/// Width and height are those of the picture as it is shown, and 0 when there is none.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Facts {
    pub state: State,
    pub width: u32,
    pub height: u32,
    /// 0 when it has none.
    pub duration_ms: u32,
    /// Width and height are those of a small picture that Windows made of the file, so only
    /// the proportions count.
    pub approximate: bool,
}

impl Facts {
    pub fn without_picture(state: State) -> Self {
        Self {
            state,
            width: 0,
            height: 0,
            duration_ms: 0,
            approximate: false,
        }
    }

    pub fn longer_side(self) -> u32 {
        self.width.max(self.height)
    }

    /// Facts come from a process that is not trusted.
    pub fn checked(self) -> Self {
        let has_size = self.width > 0 && self.height > 0;
        match self.state {
            State::Picture | State::Itself if !has_size => Self {
                duration_ms: self.duration_ms,
                ..Self::without_picture(State::Damaged)
            },
            State::Thumbnail if !has_size => Self::without_picture(State::Unknown),
            State::Picture | State::Itself | State::Thumbnail => self,
            state => Self {
                duration_ms: self.duration_ms,
                ..Self::without_picture(state)
            },
        }
    }
}

/// Changes with the contents of a file.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Version {
    pub size: u64,
    /// Nanoseconds since 1970.
    pub modified: i64,
}

impl Version {
    pub fn of(metadata: &Metadata) -> Self {
        let modified = metadata.modified().unwrap_or(UNIX_EPOCH);
        let nanoseconds = |time: std::time::Duration| i64::try_from(time.as_nanos());
        Self {
            size: metadata.len(),
            modified: match modified.duration_since(UNIX_EPOCH) {
                Ok(after) => nanoseconds(after).unwrap_or(i64::MAX),
                Err(before) => nanoseconds(before.duration()).map_or(i64::MIN, |ns| -ns),
            },
        }
    }
}
