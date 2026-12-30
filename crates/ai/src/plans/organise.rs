//! Places for the items of a folder. The model chooses among the folders that it is shown, or
//! names a new one. The application decides what these are.

use super::names::{self, Existing};
use super::rename::{batches, glimpse, is_about_one, show};
use super::{Known, Made, Plan, Plans, is_inside, key_of, look_up, names_in};
use crate::asking::{Data, ask, ask_seeing, in_order, instruction, language, list, object};
use crate::clock::Date;
use crate::job::Job;
use crate::model::{Part, tokens};
use gf_access::Closed;
use gf_contracts::ai::{AiUpdate, ChangeKind, ChangePlan, ProposedChange, ReadCategory};
use gf_contracts::browse::{GetLocations, KnownFolder};
use gf_contracts::library::{GetFavorites, GetFrequent, RecentQuery};
use gf_contracts::path::{path_from_text, path_text};
use gf_contracts::{Empty, ErrorCode, ErrorInfo, FileKind, ItemRef, TimestampMs};
use gf_runtime::{Context, Result};
use serde_json::{Value, json};
use std::cmp::Reverse;
use std::collections::{HashMap, HashSet};
use std::fs::{self, DirEntry};
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::time::{Duration, Instant};

const MOST: usize = 2_000;
const BATCH: usize = 30;
const MOST_NEW: usize = 40;
/// Folders that the model can choose from.
const MOST_OFFERED: usize = 200;
/// Of these, folders in the one that is organised.
const MOST_OWN: usize = 100;
/// Favourites and the like whose folders are offered too.
const MOST_PLACES: usize = 40;
/// A drive that does not answer until then offers nothing.
const PATIENCE: Duration = Duration::from_secs(3);

pub fn organise(
    plans: &Plans,
    job: &Job,
    folder: &str,
    items: &[ItemRef],
    instruction: &str,
) -> Result<bool> {
    if !job.may_read(ReadCategory::Names) {
        return Err(ErrorCode::ConsentRequired.into());
    }
    let folder = path_from_text(folder);
    let (known, truncated) = gather(job, &folder, items)?;
    let targets = Targets::find(job, &folder, &known)?;
    let total = known.len();
    let mut sorting = Sorting {
        plan: Plan::new(job, known, Made::Places),
        folder,
        targets,
        new: vec![],
        decided: vec![None; total],
    };

    let mut failure = None;
    let mut succeeded = false;
    let mut done = 0;
    let reading = |done| {
        (job.report)(AiUpdate::Reading {
            done,
            total: total as u32,
        });
    };
    reading(0);
    let all: Vec<usize> = (0..total).collect();
    for part in all.chunks(BATCH) {
        let mut looks = vec![];
        let items = &sorting.plan.items;
        in_order(
            job,
            job.model.parallel(),
            part,
            |job, index| look(job, &items[*index]),
            |look| {
                looks.push(look);
                done += 1;
                reading(done);
                Ok(())
            },
        )?;
        let mut lines = HashMap::new();
        for (&index, (taken, about)) in part.iter().zip(looks) {
            let known = &mut sorting.plan.items[index];
            known.taken_ms = taken;
            lines.insert(index, describe(known, about));
        }
        let size = |index: usize| tokens(&lines[&index].to_string()) + 10;
        for batch in batches(job, BATCH, part, size) {
            match sorting.ask(job, instruction, &batch, &lines) {
                Ok(answer) => {
                    succeeded = true;
                    sorting.decide(&batch, &answer);
                }
                Err(error) if is_about_one(&error) => {
                    failure = Some(error);
                    sorting.decide(&batch, &Value::Null);
                }
                Err(error) => return Err(error),
            }
        }
        // Before it is shown, so that it can be applied as soon as it is seen.
        plans.keep(sorting.plan.clone());
        (job.report)(AiUpdate::Plan {
            plan: sorting.shown(),
        });
    }
    if total == 0 {
        plans.keep(sorting.plan.clone());
        (job.report)(AiUpdate::Plan {
            plan: sorting.shown(),
        });
    }
    match failure {
        Some(error) if !succeeded => Err(error),
        _ => Ok(truncated),
    }
}

/// The items to sort. Whoever asks can only name items of the folder.
fn gather(job: &Job, folder: &Path, items: &[ItemRef]) -> Result<(Vec<Known>, bool)> {
    let (at, closed) = (folder.to_owned(), job.closed.clone());
    if items.is_empty() {
        return job.wait(move |_| files_in(&closed, &at), || {});
    }
    let (known, truncated) = look_up(job, items, MOST)?;
    let parents: HashSet<PathBuf> = known.iter().map(|known| known.item.folder()).collect();
    let check = move |_: &Context| {
        let folder = key_of(&super::existing_folder(&closed, &at)?);
        for parent in parents {
            if key_of(&gf_access::real(&parent)?) != folder {
                return Err(ErrorCode::InvalidRequest.into());
            }
        }
        Ok(())
    };
    job.wait(check, || {})?;
    Ok((known, truncated))
}

fn files_in(closed: &Closed, folder: &Path) -> Result<(Vec<Known>, bool)> {
    super::existing_folder(closed, folder)?;
    let entries = fs::read_dir(folder).map_err(|error| ErrorInfo::from_io(&error))?;
    let mut paths: Vec<PathBuf> = entries
        .flatten()
        .filter(|entry| !is_hidden(entry))
        .map(|entry| entry.path())
        .collect();
    paths.sort();
    // One that cannot be read now cannot be moved either.
    let mut files = paths
        .into_iter()
        .filter(|path| closed.check(path).is_ok())
        .filter_map(|path| Known::at(path).ok())
        .filter(|known| !known.item.is_folder());
    let known: Vec<Known> = files.by_ref().take(MOST).collect();
    let truncated = files.next().is_some();
    Ok((known, truncated))
}

/// Belongs to Windows or to an application, not to the user.
fn is_hidden(entry: &DirEntry) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        const HIDDEN_OR_SYSTEM: u32 = 0x2 | 0x4;
        let hidden = |info: fs::Metadata| info.file_attributes() & HIDDEN_OR_SYSTEM != 0;
        if entry.metadata().is_ok_and(hidden) {
            return true;
        }
    }
    let name = entry.file_name().to_string_lossy().to_lowercase();
    name.starts_with(['.', '~']) || name == "desktop.ini" || name == "thumbs.db"
}

/// The folders in one that is open, without closed ones.
fn folders_in(folder: &Path, closed: &Closed) -> Vec<PathBuf> {
    let entries = fs::read_dir(folder).into_iter().flatten().flatten();
    let mut folders: Vec<PathBuf> = entries
        // A link can lead to a folder.
        .filter(|entry| entry.file_type().is_ok_and(|kind| !kind.is_file()))
        .filter(|entry| !is_hidden(entry))
        .map(|entry| entry.path())
        .filter(|path| closed.check(path).is_ok_and(|real| real.is_dir()))
        .collect();
    folders.sort();
    folders
}

/// Existing folders that can take items in.
struct Targets {
    /// Their positions are what the model answers with.
    offered: Vec<PathBuf>,
    /// All of the folder that is organised, by the key of the name.
    own: HashMap<String, PathBuf>,
    /// Everything in that folder. A new folder cannot have one of these names.
    names: Existing,
}

impl Targets {
    fn find(job: &Job, folder: &Path, items: &[Known]) -> Result<Self> {
        let leaving: Vec<PathBuf> = items
            .iter()
            .filter(|known| known.item.is_folder())
            .map(|known| known.item.path.clone())
            .collect();
        let (at, closed) = (folder.to_owned(), job.closed.clone());
        let places = places(job)?;
        let look = move |_: &Context| {
            let names = names_in(std::iter::once(at.clone()).collect())?;
            let mut open = Open {
                seen: HashSet::from([key_of(&gf_access::real(&at)?)]),
                leaving: leaving
                    .iter()
                    .map(|folder| gf_access::real(folder))
                    .collect::<Result<_>>()?,
                closed,
            };
            let own: Vec<PathBuf> = folders_in(&at, &open.closed)
                .into_iter()
                .filter(|folder| open.take(folder))
                .collect();
            let mut offered: Vec<PathBuf> = own.iter().take(MOST_OWN).cloned().collect();
            let (places, inside): (Vec<_>, Vec<_>) =
                look_into(places, &open.closed).into_iter().unzip();
            let others = places.into_iter().chain(inside.into_iter().flatten());
            offered.extend(others.filter(|folder| open.take(folder)));
            offered.truncate(MOST_OFFERED);
            let key = |folder: &PathBuf| Some(names::key(&path_text(folder.file_name()?)));
            Ok(Self {
                offered,
                own: own
                    .into_iter()
                    .filter_map(|folder| Some((key(&folder)?, folder)))
                    .collect(),
                names,
            })
        };
        let mut targets = job.wait(look, || {})?;
        let mut left = job.model.room() / 4;
        let fit = targets.offered.iter().take_while(|folder| {
            let size = tokens(&path_text(folder)) + 10;
            let fits = size <= left;
            left = left.saturating_sub(size);
            fits
        });
        let fit = fit.count();
        targets.offered.truncate(fit);
        Ok(targets)
    }
}

/// Decides which folders may be offered, each once.
struct Open {
    seen: HashSet<String>,
    /// These move themselves.
    leaving: Vec<PathBuf>,
    closed: Closed,
}

impl Open {
    fn take(&mut self, folder: &Path) -> bool {
        let Ok(real) = self.closed.check(folder) else {
            return false;
        };
        real.is_dir()
            && !self.leaving.iter().any(|leaving| is_inside(&real, leaving))
            && self.seen.insert(key_of(&real))
    }
}

/// Folders that the user works with. Without them the plan is still useful.
fn places(job: &Job) -> Result<Vec<PathBuf>> {
    let ask = |ctx: &Context| {
        let mut places = vec![];
        if let Ok(favorites) = ctx.call::<GetFavorites>(Empty {}) {
            let items = favorites.items.into_iter();
            let folders = items.filter(|item| item.folder != Some(false));
            places.extend(folders.map(|item| item.path));
        }
        if let Ok(locations) = ctx.call::<GetLocations>(Empty {}) {
            let known = locations.items.into_iter().filter(|location| {
                let elsewhere = location
                    .known
                    .is_some_and(|known| known != KnownFolder::Home);
                elsewhere && location.online
            });
            places.extend(known.map(|location| location.path));
        }
        if let Ok(frequent) = ctx.call::<GetFrequent>(RecentQuery { limit: 20 }) {
            let folders = frequent.items.into_iter().filter(|item| item.folder);
            places.extend(folders.map(|item| item.path));
        }
        let mut seen = HashSet::new();
        places.retain(|place| seen.insert(names::key(place)));
        places.truncate(MOST_PLACES);
        Ok(places
            .iter()
            .map(|place| path_from_text(place))
            .filter(|place| super::is_plain(place))
            .collect())
    };
    job.wait(ask, || {})
}

/// Each place with the folders in it. All at once, because one of them can be far away.
pub fn look_into(places: Vec<PathBuf>, closed: &Closed) -> Vec<(PathBuf, Vec<PathBuf>)> {
    let (found, results) = mpsc::channel();
    for (order, place) in places.into_iter().enumerate() {
        let (found, closed) = (found.clone(), closed.clone());
        let look = move || {
            if closed.check(&place).is_ok_and(|real| real.is_dir()) {
                let inside = folders_in(&place, &closed);
                let _ = found.send((order, (place, inside)));
            }
        };
        // Without a thread this place is not offered.
        let _ = std::thread::Builder::new()
            .name("ai-places".into())
            .spawn(look);
    }
    drop(found);
    let end = Instant::now() + PATIENCE;
    let mut all = vec![];
    while let Ok(place) = results.recv_timeout(end.saturating_duration_since(Instant::now())) {
        all.push(place);
    }
    all.sort_by_key(|(order, _)| *order);
    all.into_iter().map(|(_, place)| place).collect()
}

/// One file at a time, so that none can speak for another. What the model writes here is data
/// in the next question.
fn look(job: &Job, known: &Known) -> Result<(Option<TimestampMs>, Option<String>)> {
    let taken = job.taken(&known.item);
    if known.item.is_folder() {
        return Ok((taken, inside(job, known)?));
    }
    let Some(seen) = glimpse(job, known)? else {
        return Ok((taken, None));
    };
    let data = Data::new();
    let system = "Tell in one sentence of at most 25 words what this file is and what it is for. \
                  Name the project, organisation or event that it belongs to, if it tells.";
    let system = system.to_owned() + &data.rule();
    let mut parts = vec![];
    let pictures = show(job, &data, known, Some(seen), &mut parts);
    let schema = object(json!({ "about": { "type": "string" } }));
    match ask_seeing::<Value>(job, system, parts, pictures, schema, 200) {
        Ok(answer) => {
            let about = answer.as_ref().and_then(|answer| answer["about"].as_str());
            Ok((taken, about.and_then(names::sentence)))
        }
        // Its name can be enough.
        Err(error) if is_about_one(&error) => Ok((taken, None)),
        Err(error) => Err(error),
    }
}

/// A few names of what is in a folder.
fn inside(job: &Job, known: &Known) -> Result<Option<String>> {
    let (path, closed) = (known.item.path.clone(), job.closed.clone());
    let look = move |_: &Context| {
        let entries = fs::read_dir(&path).into_iter().flatten().flatten();
        let names = entries
            .filter(|entry| !is_hidden(entry) && closed.check(&entry.path()).is_ok())
            .take(10)
            .map(|entry| path_text(entry.file_name()));
        Ok(names.collect::<Vec<_>>().join(", "))
    };
    let names = job.wait(look, || {})?;
    Ok(names::sentence(&names).map(|names| format!("Contains {names}")))
}

fn describe(known: &Known, about: Option<String>) -> Value {
    let day = known.taken_ms.or(known.item.modified_ms);
    let day = day.and_then(Date::of);
    json!({
        "name": known.item.name,
        "kind": known.item.kind,
        "date": day.map(|day| day.to_string()),
        "about": about,
    })
}

#[derive(Debug, Clone)]
enum Place {
    Stays,
    Existing(PathBuf, Option<String>),
    /// Position in `Sorting::new`.
    New(usize, Option<String>),
}

struct Sorting {
    plan: Plan,
    folder: PathBuf,
    targets: Targets,
    /// Names of new folders. Their numbers in the contract follow those of the items.
    new: Vec<String>,
    decided: Vec<Option<Place>>,
}

impl Sorting {
    fn ask(
        &self,
        job: &Job,
        wanted: &str,
        batch: &[usize],
        lines: &HashMap<usize, Value>,
    ) -> Result<Value> {
        let task = format!(
            "You sort files into folders by what they are about and what they are for. For each \
             file choose one: `folder`, the number of an existing folder that clearly fits, \
             which is the best choice; or `new_folder`, a short name for a new folder that \
             several files share, preferably one that was chosen before, written in exactly the \
             same way; or null for both, when you cannot tell where it belongs or it should stay. \
             Decide about each file by itself. `reason` tells the user in a few words why the \
             file belongs there, in {}. Name new folders in the language of the existing ones.",
            language(&job.language)?
        );
        let data = Data::new();
        let mut parts: Vec<Part> = instruction(wanted).into_iter().collect();
        let mut show = |label, text: &str| parts.push(Part::Text(data.wrap(label, text)));
        let folders = self.targets.offered.iter().enumerate();
        let folders = folders
            .map(|(number, path)| json!({ "folder": number, "path": path_text(path) }).to_string());
        show("existing-folders", &folders.collect::<Vec<_>>().join("\n"));
        if !self.new.is_empty() {
            show("chosen-before", &self.new.join("\n"));
        }
        let files = batch.iter().enumerate().map(|(number, index)| {
            let mut line = lines[index].clone();
            line["file"] = number.into();
            line.to_string()
        });
        show("files", &files.collect::<Vec<_>>().join("\n"));
        let schema = object(json!({ "files": list(object(json!({
            "file": { "type": "integer" },
            "folder": { "type": ["integer", "null"] },
            "new_folder": { "type": ["string", "null"] },
            "reason": { "type": ["string", "null"] },
        }))) }));
        let answer = ask(job, task + &data.rule(), parts, schema, 4_000)?;
        answer.ok_or_else(|| ErrorCode::Internal.into())
    }

    /// Files without a usable answer stay where they are.
    fn decide(&mut self, batch: &[usize], answer: &Value) {
        for choice in answer["files"].as_array().into_iter().flatten() {
            let number = choice["file"]
                .as_u64()
                .and_then(|n| usize::try_from(n).ok());
            let Some(index) = number.and_then(|number| batch.get(number)) else {
                continue;
            };
            if self.decided[*index].is_none() {
                self.decided[*index] = Some(self.place(choice));
            }
        }
        for index in batch {
            self.decided[*index].get_or_insert(Place::Stays);
            self.plan.items[*index].offered = true;
        }
    }

    fn place(&mut self, choice: &Value) -> Place {
        let reason = choice["reason"].as_str().and_then(names::sentence);
        if let Some(number) = choice["folder"].as_u64() {
            let target = usize::try_from(number).ok();
            let target = target.and_then(|number| self.targets.offered.get(number));
            return match target {
                Some(target) => Place::Existing(target.clone(), reason),
                None => Place::Stays,
            };
        }
        let Some(name) = choice["new_folder"].as_str().and_then(names::clean) else {
            return Place::Stays;
        };
        let key = names::key(&name);
        if let Some(own) = self.targets.own.get(&key) {
            return Place::Existing(own.clone(), reason);
        }
        if let Some(earlier) = self.new.iter().position(|new| names::key(new) == key) {
            return Place::New(earlier, reason);
        }
        // Something that cannot take files in has this name.
        let occupied = self.targets.names.get(&self.folder, &name).is_some();
        if occupied || self.new.len() == MOST_NEW || names::check(&name).is_err() {
            return Place::Stays;
        }
        self.new.push(name);
        Place::New(self.new.len() - 1, reason)
    }

    /// Existing folders come first, the ones with the most files before the others.
    fn shown(&self) -> ChangePlan {
        type Moved<'a> = Vec<(usize, &'a Option<String>)>;
        let mut groups: Vec<(Option<usize>, PathBuf, Moved)> = vec![];
        let mut kept = vec![];
        for (index, place) in self.decided.iter().enumerate() {
            let (new, target, reason) = match place {
                None => continue,
                Some(Place::Stays) => {
                    kept.push(self.plan.items[index].kept(index));
                    continue;
                }
                Some(Place::Existing(target, reason)) => (None, target.clone(), reason),
                Some(Place::New(new, reason)) => {
                    let target = self.folder.join(path_from_text(&self.new[*new]));
                    (Some(*new), target, reason)
                }
            };
            match groups.iter_mut().find(|(_, known, _)| *known == target) {
                Some((_, _, moved)) => moved.push((index, reason)),
                None => groups.push((new, target, vec![(index, reason)])),
            }
        }
        groups.sort_by_key(|(new, _, moved)| (new.is_some(), Reverse(moved.len())));

        let mut changes = vec![];
        for (new, target, moved) in groups {
            let target = path_text(&target);
            if let Some(new) = new {
                changes.push(ProposedChange {
                    id: (self.plan.items.len() + new) as u32,
                    path: target.clone(),
                    change: ChangeKind::CreateFolder,
                    kind: FileKind::Folder,
                    size: None,
                    taken_ms: None,
                    modified_ms: None,
                    label: None,
                    reason: None,
                    renumbered: None,
                    problem: None,
                });
            }
            for (index, reason) in moved {
                let target = target.clone();
                changes.push(ProposedChange {
                    reason: reason.clone(),
                    ..self.plan.items[index].change(index, ChangeKind::Move { target })
                });
            }
        }
        self.plan.shown(changes, vec![], kept)
    }
}
