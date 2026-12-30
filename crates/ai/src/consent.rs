//! What the stored settings allow, and what each request has to read.

use gf_contracts::ai::{AiRequest, ModelPlace, ReadCategory, ReadPermission};
use gf_contracts::settings::{GetSettings, SetSettings, SettingsChanged, SettingsMap};
use gf_contracts::{Empty, ErrorCode, FileKind};
use gf_runtime::{Context, Result};
use serde::de::DeserializeOwned;
use serde_json::json;
use std::collections::BTreeMap;

pub const ENABLED: &str = "ai.enabled";
const CONTENTS: &str = "ai.readContents";
const IMAGES: &str = "ai.readImages";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Settings {
    pub enabled: bool,
    pub place: ModelPlace,
    names: ReadPermission,
    contents: ReadPermission,
    images: ReadPermission,
}

impl Settings {
    pub fn read(ctx: &Context) -> Result<Self> {
        let values = ctx.call::<GetSettings>(Empty {})?.values;
        // A value that this version does not know counts as the default.
        fn value<T: DeserializeOwned>(value: Option<&serde_json::Value>, default: T) -> T {
            value
                .and_then(|value| T::deserialize(value).ok())
                .unwrap_or(default)
        }
        Ok(Self {
            enabled: value(values.get(ENABLED), false),
            place: value(values.get("ai.model"), ModelPlace::Local),
            names: value(values.get("ai.readNames"), ReadPermission::Allow),
            contents: value(values.get(CONTENTS), ReadPermission::Ask),
            images: value(values.get(IMAGES), ReadPermission::Ask),
        })
    }

    fn of(&self, category: ReadCategory) -> ReadPermission {
        match category {
            ReadCategory::Names => self.names,
            ReadCategory::Contents => self.contents,
            ReadCategory::Images => self.images,
        }
    }

    /// Everything that the request may read, with what the user allowed for this once.
    pub fn allowed(&self, once: &[ReadCategory]) -> Vec<ReadCategory> {
        let may = |category: &ReadCategory| match self.of(*category) {
            ReadPermission::Allow => true,
            ReadPermission::Ask => once.contains(category),
            ReadPermission::Deny => false,
        };
        let mut all = vec![
            ReadCategory::Names,
            ReadCategory::Contents,
            ReadCategory::Images,
        ];
        all.retain(may);
        all
    }

    /// Fails when one of the categories that the request cannot do without is not allowed.
    pub fn demand(&self, needed: &[ReadCategory], once: &[ReadCategory]) -> Result<()> {
        // What the user cannot change by answering a question comes first.
        if needed.iter().any(|c| self.of(*c) == ReadPermission::Deny) {
            return Err(ErrorCode::NotAllowed.into());
        }
        let allowed = self.allowed(once);
        if needed.iter().any(|category| !allowed.contains(category)) {
            return Err(ErrorCode::ConsentRequired.into());
        }
        Ok(())
    }
}

/// Before another server receives what the model reads. The user gave the permission for the
/// one that they knew, so they are asked again.
pub fn withdraw(ctx: &Context) -> Result<()> {
    let settings = Settings::read(ctx)?;
    let values: BTreeMap<_, _> = [(CONTENTS, settings.contents), (IMAGES, settings.images)]
        .into_iter()
        .filter(|(_, permission)| *permission == ReadPermission::Allow)
        .map(|(key, _)| (key.into(), json!(ReadPermission::Ask)))
        .collect();
    if !values.is_empty() {
        ctx.call::<SetSettings>(SettingsMap { values })?;
    }
    Ok(())
}

/// Whether a change concerns this module, and whether it turns AI off.
pub fn concerns(change: &SettingsChanged) -> (bool, bool) {
    let mut keys = change.values.keys().chain(&change.reset);
    let off = match change.values.get(ENABLED) {
        Some(value) => *value != true,
        None => change.reset.iter().any(|key| key == ENABLED),
    };
    (keys.any(|key| key.starts_with("ai.")), off)
}

/// What the request cannot do without. Everything else is read when it is allowed and left out
/// when it is not. `kind` is the kind of the one item that the request is about.
pub fn needed(request: &AiRequest, kind: Option<FileKind>) -> Vec<ReadCategory> {
    use ReadCategory::{Contents, Names};
    let inside = kind.and_then(inside);
    match request {
        AiRequest::Rename { .. } | AiRequest::Organise { .. } | AiRequest::Find { .. } => {
            vec![Names]
        }
        AiRequest::FindSimilar { .. } | AiRequest::SuggestNames { .. } => {
            [Names].into_iter().chain(inside).collect()
        }
        AiRequest::Summarise { .. }
        | AiRequest::Translate { .. }
        | AiRequest::ExtractTables { .. } => vec![inside.unwrap_or(Contents)],
        AiRequest::Transcribe { .. } => vec![Contents],
        AiRequest::Interpret { .. } => vec![],
    }
}

/// How a model gets to know what is in a file of this kind.
fn inside(kind: FileKind) -> Option<ReadCategory> {
    match kind {
        FileKind::Image | FileKind::Video | FileKind::Design => Some(ReadCategory::Images),
        FileKind::Document
        | FileKind::Spreadsheet
        | FileKind::Presentation
        | FileKind::Pdf
        | FileKind::Text
        | FileKind::Code => Some(ReadCategory::Contents),
        _ => None,
    }
}
