//! What the stored settings allow, and what each request reads.

use ReadCategory::{Contents, Images, Names};
use gf_contracts::ai::{AiRequest, ModelPlace, ReadCategory, ReadPermission};
use gf_contracts::settings::{GetSettings, SetSettings, SettingsChanged, SettingsMap};
use gf_contracts::{Empty, ErrorCode, FileKind};
use gf_runtime::{Context, Result};
use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use std::cell::Cell;
use std::collections::BTreeMap;

pub const ENABLED: &str = "ai.enabled";
const MODEL: &str = "ai.model";
const NAMES: &str = "ai.readNames";
const CONTENTS: &str = "ai.readContents";
const IMAGES: &str = "ai.readImages";
/// The server for which the user allowed to read contents and pictures. Without it, `allow`
/// counts for this computer only. Written by this module and by nobody else.
const ALLOWED_FOR: &str = "ai.allowedFor";

const ALL: [(ReadCategory, &str); 3] = [(Names, NAMES), (Contents, CONTENTS), (Images, IMAGES)];

thread_local! {
    /// This thread changes the settings for the application. The listeners run on it too.
    static OURS: Cell<bool> = const { Cell::new(false) };
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Settings {
    pub enabled: bool,
    pub place: ModelPlace,
    names: ReadPermission,
    contents: ReadPermission,
    images: ReadPermission,
    allowed_for: Option<String>,
}

/// A value that this version does not know counts as the default.
fn value<T: DeserializeOwned>(value: Option<&Value>, default: T) -> T {
    value
        .and_then(|value| T::deserialize(value).ok())
        .unwrap_or(default)
}

fn permission(category: ReadCategory, stored: Option<&Value>) -> ReadPermission {
    let default = match category {
        Names => ReadPermission::Allow,
        Contents | Images => ReadPermission::Ask,
    };
    value(stored, default)
}

impl Settings {
    pub fn read(ctx: &Context) -> Result<Self> {
        let values = ctx.call::<GetSettings>(Empty {})?.values;
        Ok(Self {
            enabled: value(values.get(ENABLED), false),
            place: value(values.get(MODEL), ModelPlace::Local),
            names: permission(Names, values.get(NAMES)),
            contents: permission(Contents, values.get(CONTENTS)),
            images: permission(Images, values.get(IMAGES)),
            allowed_for: value(values.get(ALLOWED_FOR), None),
        })
    }

    fn of(&self, category: ReadCategory) -> ReadPermission {
        match category {
            Names => self.names,
            Contents => self.contents,
            Images => self.images,
        }
    }

    /// Asks again for what the user did not allow for the server that receives it. `None` is
    /// this computer.
    pub fn use_for(&mut self, ctx: &Context, server: Option<&str>) {
        let changes = self.changes_for(server, &[]);
        if changes.is_empty() {
            return;
        }
        for permission in [&mut self.contents, &mut self.images] {
            if *permission == ReadPermission::Allow {
                *permission = ReadPermission::Ask;
            }
        }
        // The settings show it too. If they cannot be written, it is found out again next time.
        let _ = store(ctx, changes);
    }

    /// What has to be stored when this server is used from now on, and the user has just allowed
    /// the categories in `anew`.
    fn changes_for(&self, server: Option<&str>, anew: &[&str]) -> Values {
        let mut changes = Values::new();
        if server.is_none() {
            // The earlier permission for a server was replaced by one for this computer.
            if !anew.is_empty() && self.allowed_for.is_some() {
                changes.insert(ALLOWED_FOR.into(), Value::Null);
            }
        } else if self.allowed_for.as_deref() != server {
            for (key, permission) in [(CONTENTS, self.contents), (IMAGES, self.images)] {
                if permission != ReadPermission::Allow {
                    continue;
                }
                if anew.contains(&key) {
                    changes.insert(ALLOWED_FOR.into(), json!(server));
                } else {
                    changes.insert(key.into(), json!(ReadPermission::Ask));
                }
            }
        }
        changes
    }

    /// Everything that the task may read. Fails when it cannot do without something that is not
    /// allowed. `once` is what the user allowed for this task only.
    pub fn grant(&self, uses: &Uses, once: &[ReadCategory]) -> Result<Vec<Granted>> {
        // What the user cannot change by answering a question comes first.
        let denied = |category: &ReadCategory| self.of(*category) == ReadPermission::Deny;
        if self.names == ReadPermission::Deny || uses.needed.iter().any(denied) {
            return Err(ErrorCode::NotAllowed.into());
        }
        let grant = |category: &ReadCategory| {
            let once = match self.of(*category) {
                ReadPermission::Allow => false,
                ReadPermission::Ask if once.contains(category) => true,
                _ => return None,
            };
            let category = *category;
            Some(Granted { category, once })
        };
        let needed: Option<Vec<_>> = uses.needed.iter().map(grant).collect();
        let mut granted = needed.ok_or(ErrorCode::ConsentRequired)?;
        granted.extend(uses.helpful.iter().filter_map(grant));
        Ok(granted)
    }
}

type Values = BTreeMap<String, Value>;

fn store(ctx: &Context, values: Values) -> Result<()> {
    if !values.is_empty() {
        let before = OURS.replace(true);
        let stored = ctx.call::<SetSettings>(SettingsMap { values });
        OURS.set(before);
        stored?;
    }
    Ok(())
}

/// A category that a task may read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Granted {
    pub category: ReadCategory,
    /// For this task only, while the setting says that the user is asked.
    once: bool,
}

/// Before another server receives what the model reads. The user gave the permission for the
/// one that they knew, so they are asked again.
pub fn withdraw(ctx: &Context) -> Result<()> {
    let settings = Settings::read(ctx)?;
    let allowed = [(CONTENTS, settings.contents), (IMAGES, settings.images)]
        .into_iter()
        .filter(|(_, permission)| *permission == ReadPermission::Allow);
    let ask = allowed.map(|(key, _)| (key.into(), json!(ReadPermission::Ask)));
    store(ctx, ask.collect())
}

/// Follows a change of the settings that the user made: `allow` counts for the server that is
/// chosen now, and for no other one. `server` finds that out, `None` when none is set up.
pub fn follow(
    ctx: &Context,
    change: &SettingsChanged,
    server: impl FnOnce() -> Option<String>,
) -> Result<()> {
    let allow = json!(ReadPermission::Allow);
    let mut anew = vec![CONTENTS, IMAGES];
    anew.retain(|key| change.values.get(*key) == Some(&allow));
    if OURS.get() || anew.is_empty() && !change.values.contains_key(MODEL) {
        return Ok(());
    }
    let settings = Settings::read(ctx)?;
    let server = match settings.place {
        ModelPlace::Local => None,
        ModelPlace::Cloud => match server() {
            // Before one is set up, the permissions are withdrawn.
            None => return Ok(()),
            server => server,
        },
    };
    store(ctx, settings.changes_for(server.as_deref(), &anew))
}

/// Tells what the user no longer allows after this change. `None` when it takes nothing away.
pub fn withdraws(change: &SettingsChanged) -> Option<impl Fn(&Granted) -> bool> {
    let of = |(category, key): (ReadCategory, &str)| {
        let value = change.values.get(key);
        let changed = value.is_some() || change.reset.iter().any(|reset| reset == key);
        let now = permission(category, value);
        (changed && now != ReadPermission::Allow).then_some((category, now))
    };
    let less: Vec<_> = ALL.into_iter().filter_map(of).collect();
    let takes_away = !less.is_empty() && !OURS.get();
    let withdrawn = move |granted: &Granted| {
        let denied = |permission| permission == ReadPermission::Deny || !granted.once;
        let mut less = less.iter();
        less.any(|(category, now)| *category == granted.category && denied(*now))
    };
    takes_away.then_some(withdrawn)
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

/// What a request reads, as the table in docs/design/screens/ai.md says.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Uses {
    needed: &'static [ReadCategory],
    /// Read when it is allowed.
    helpful: &'static [ReadCategory],
}

/// `kind` is the kind of the one item that the request is about.
pub fn uses(request: &AiRequest, kind: Option<FileKind>) -> Uses {
    let (needed, helpful): (&[_], &[_]) = match request {
        AiRequest::Summarise { .. }
        | AiRequest::Translate { .. }
        | AiRequest::ExtractTables { .. }
        | AiRequest::Transcribe { .. } => (&[Names, Contents], &[]),
        AiRequest::FindSimilar { .. } if kind == Some(FileKind::Image) => (&[Names, Images], &[]),
        AiRequest::FindSimilar { .. } => (&[Names], &[Contents]),
        AiRequest::Find { .. }
        | AiRequest::Rename { .. }
        | AiRequest::Organise { .. }
        | AiRequest::SuggestNames { .. } => (&[Names], &[Contents, Images]),
        // Shows the model no names. The command that it finds asks for itself.
        AiRequest::Interpret { .. } => (&[], &[]),
    };
    Uses { needed, helpful }
}
