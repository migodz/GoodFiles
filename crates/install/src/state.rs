//! Which version runs. A plain value; [`crate::Installation`] stores it.

use crate::installation::is_name;
use semver::{BuildMetadata, Version};
use serde::{Deserialize, Serialize};

/// The version in the folder with this name. `1.2.0+2` is a repair of `1.2.0`: always compare
/// what this returns, never the names.
pub fn version_of(name: &str) -> Option<Version> {
    let mut version = Version::parse(name).ok()?;
    version.build = BuildMetadata::EMPTY;
    Some(version)
}

/// The names are those of folders in `versions`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct State {
    /// Starts when the user opens the application.
    pub current: String,
    /// Complete, and becomes current at the next start.
    pub next: Option<String>,
    /// Set from the first start of a new version until that version reports that it works.
    pub trial: Option<Trial>,
    /// The last update that was taken back, so that it is not installed again by itself.
    pub failed: Option<Failure>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Failure {
    pub version: String,
    /// For reports of problems; not shown to the user.
    pub reason: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Trial {
    /// Comes back when the new version does not work.
    pub previous: String,
    /// Starts that ended without an answer, because the computer or the launcher stopped.
    pub starts: u32,
}

/// What a start of the application has to do beyond starting [`State::current`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Attempt {
    Plain,
    /// The version is new: wait until it reports that it works, or take it back.
    Watched,
}

/// The computer can lose power during a first start, which says nothing about the version.
/// Twice in a row, it probably does.
const MOST_STARTS: u32 = 2;

impl State {
    pub fn new(current: String) -> Self {
        Self {
            current,
            ..Self::default()
        }
    }

    /// The content of the file. `None` when it is damaged or something else.
    pub fn read(content: &[u8]) -> Option<Self> {
        let state = serde_json::from_slice::<Self>(content).ok()?;
        let is_valid = state.names().all(is_name);
        is_valid.then_some(state)
    }

    /// Decides what starts now. Call it only when the current version is not running: two
    /// versions at a time would use the same data.
    pub fn begin(&mut self, complete: impl Fn(&str) -> bool) -> Attempt {
        if let Some(trial) = &self.trial
            && trial.starts >= MOST_STARTS
        {
            self.take_back("no answer from two starts");
        }
        if let Some(next) = self.next.take()
            && next != self.current
            && complete(&next)
        {
            // A trial that is still open never proved its version, so the one before it stays
            // the one to come back to.
            let current = std::mem::replace(&mut self.current, next);
            let previous = self.trial.take().map_or(current, |trial| trial.previous);
            self.trial = Some(Trial {
                previous,
                starts: 0,
            });
        }
        match &mut self.trial {
            Some(trial) => {
                trial.starts += 1;
                Attempt::Watched
            }
            None => Attempt::Plain,
        }
    }

    /// The current version works.
    pub fn confirm(&mut self) {
        self.trial = None;
        self.failed = None;
    }

    /// The user closed the new version before it could report. That says nothing about it.
    pub fn undecided(&mut self) {
        if let Some(trial) = &mut self.trial {
            trial.starts = trial.starts.saturating_sub(1);
        }
    }

    /// The new version does not work: the one before it is current again. Does nothing
    /// outside a trial.
    pub fn take_back(&mut self, reason: &str) {
        if let Some(trial) = self.trial.take() {
            self.failed = Some(Failure {
                version: std::mem::replace(&mut self.current, trial.previous),
                reason: reason.into(),
            });
        }
    }

    /// Whether this version is the one that was taken back. Nothing installs it again unless the
    /// user asks for it.
    pub fn has_failed(&self, version: &Version) -> bool {
        let failed = self.failed.as_ref();
        failed
            .and_then(|failed| version_of(&failed.version))
            .as_ref()
            == Some(version)
    }

    pub(crate) fn names(&self) -> impl Iterator<Item = &str> {
        let previous = self.trial.as_ref().map(|trial| &trial.previous);
        std::iter::once(&self.current)
            .chain(&self.next)
            .chain(previous)
            .map(String::as_str)
    }

    /// Whether the folder is still needed.
    pub fn uses(&self, name: &str) -> bool {
        self.names().any(|used| used == name)
    }
}
