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

/// All that a click in the interface can change together with `allow`.
const CLICKED: [&str; 4] = [MODEL, NAMES, CONTENTS, IMAGES];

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

/// Follows a change of the settings that somebody else made: an `allow` that the user clicked
/// counts for the server that is chosen now, and for no other one. `server` finds that out,
/// `None` when none is set up.
///
/// `settings.import` tells its values in the same way, and what a file allows counts only for
/// the server that the file names. A click never changes [`ALLOWED_FOR`] or anything of another
/// kind, while an exported file has at least [`ENABLED`] beside an `allow`. Only a file that was
/// written by hand can look like a click; that ends when `settings` leaves out
/// `gf_contracts::settings::NOT_IN_FILES`, as its contract says.
pub fn follow(
    ctx: &Context,
    change: &SettingsChanged,
    server: impl FnOnce() -> Option<String>,
) -> Result<()> {
    let allow = json!(ReadPermission::Allow);
    let mut allowed = vec![CONTENTS, IMAGES];
    allowed.retain(|key| change.values.get(*key) == Some(&allow));
    let named = change.values.contains_key(ALLOWED_FOR);
    if OURS.get() || allowed.is_empty() && !named && !change.values.contains_key(MODEL) {
        return Ok(());
    }
    let clicked = change.values.keys().all(|key| CLICKED.contains(&&**key));
    let mut settings = Settings::read(ctx)?;
    let mut changes = Values::new();
    if !clicked {
        if named {
            // What the user allowed before was not for the server in the file.
            for (key, permission) in [
                (CONTENTS, &mut settings.contents),
                (IMAGES, &mut settings.images),
            ] {
                if *permission == ReadPermission::Allow && !allowed.contains(&key) {
                    *permission = ReadPermission::Ask;
                    changes.insert(key.into(), json!(ReadPermission::Ask));
                }
            }
        } else if !allowed.is_empty() && settings.allowed_for.take().is_some() {
            changes.insert(ALLOWED_FOR.into(), Value::Null);
        }
        allowed.clear();
    }
    let server = match settings.place {
        ModelPlace::Local => Some(None),
        // Before one is set up, the permissions are withdrawn.
        ModelPlace::Cloud => server().map(Some),
    };
    if let Some(server) = server {
        changes.extend(settings.changes_for(server.as_deref(), &allowed));
    }
    store(ctx, changes)
}

/// What a change of the settings took away: these categories may now be read less.
pub struct Withdrawal(Vec<(ReadCategory, ReadPermission)>);

impl Withdrawal {
    /// `None` when the change takes nothing away.
    pub fn of(change: &SettingsChanged) -> Option<Self> {
        let of = |(category, key): (ReadCategory, &str)| {
            let value = change.values.get(key);
            let changed = value.is_some() || change.reset.iter().any(|reset| reset == key);
            let now = permission(category, value);
            (changed && now != ReadPermission::Allow).then_some((category, now))
        };
        let less: Vec<_> = ALL.into_iter().filter_map(of).collect();
        (!less.is_empty() && !OURS.get()).then_some(Self(less))
    }

    pub fn takes(&self, granted: &Granted) -> bool {
        let taken = |now| now == ReadPermission::Deny || !granted.once;
        let mut less = self.0.iter();
        less.any(|(category, now)| *category == granted.category && taken(*now))
    }
}

/// How often each category was set to be asked for, and how often it was denied. Whoever reads
/// the settings compares it with an earlier one to find out what was withdrawn since then.
#[derive(Debug, Clone, Copy, Default)]
pub struct Withdrawals([[u32; 2]; 3]);

impl Withdrawals {
    pub fn add(&mut self, withdrawal: &Withdrawal) {
        for (category, now) in &withdrawal.0 {
            self.0[*category as usize][usize::from(*now == ReadPermission::Deny)] += 1;
        }
    }

    pub fn take_since(&self, before: &Self, granted: &Granted) -> bool {
        let category = granted.category as usize;
        let [asked, denied] = [0, 1].map(|now| self.0[category][now] != before.0[category][now]);
        denied || asked && !granted.once
    }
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
