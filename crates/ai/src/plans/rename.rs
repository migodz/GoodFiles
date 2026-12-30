//! New names for files. The model chooses the rules without knowing the files, and writes at
//! most a few words about each of them. The application makes the names.

use super::names::{self, Existing, Wish};
use super::{Known, Made, Plan, Plans, look_up, names_beside};
use crate::asking::{Data, ask, ask_seeing, in_order, instruction, language, list, object};
use crate::job::Job;
use crate::model::{Part, tokens};
use gf_contracts::ai::{AiUpdate, ChangeKind, DateFormat, NameRule, ReadCategory};
use gf_contracts::{ErrorCode, ErrorInfo, ItemRef};
use gf_runtime::Result;
use serde_json::{Value, json};
use std::time::{Duration, Instant};

const MOST: usize = 5_000;
/// Names that are given to the model at once when it sees nothing but them.
const BATCH: usize = 40;
const READERS: usize = 4;
const SUGGESTED: usize = 3;

pub fn rename(
    plans: &Plans,
    job: &Job,
    items: &[ItemRef],
    instruction: &str,
    rules: Option<Vec<NameRule>>,
) -> Result<bool> {
    let given = rules.is_some();
    if items.is_empty() || !rules.as_deref().is_none_or(names::are_valid) {
        return Err(ErrorCode::InvalidRequest.into());
    }
    let (known, truncated) = look_up(job, items, MOST)?;
    if known.iter().any(|known| known.item.is_folder()) {
        return Err(ErrorCode::InvalidRequest.into());
    }
    let can_write = !job.allowed.is_empty();
    let rules = match rules {
        Some(rules) => rules,
        None => choose_rules(job, instruction, can_write)?,
    };
    let write = rules.contains(&NameRule::Content);
    if write && !can_write {
        return Err(ErrorCode::ConsentRequired.into());
    }

    let mut plan = Plan::new(job, known, Made::Names { rules });
    let mut taken = vec![];
    in_order(
        job,
        READERS,
        &plan.items,
        |job, known| Ok(job.taken(&known.item)),
        |time| {
            taken.push(time);
            Ok(())
        },
    )?;
    for (known, time) in plan.items.iter_mut().zip(taken) {
        known.taken_ms = time;
    }
    let folders: Vec<_> = plan.items.iter().map(|known| known.item.clone()).collect();
    let existing = job.wait(move |_| names_beside(folders.iter()), || {})?;
    if write {
        write_labels(plans, job, &mut plan, instruction, &existing)?;
    }
    for known in &mut plan.items {
        known.offered = true;
    }

    let mut shown = plan.names(&vec![Wish::Rules; plan.items.len()], existing.clone());
    if !given && let Made::Names { rules } = &mut plan.made {
        let twice = |problem: &ErrorInfo| problem.code == ErrorCode::AlreadyExists;
        let problems = shown.changes.iter().filter_map(|c| c.problem.as_ref());
        let counts = rules.iter().any(|r| matches!(r, NameRule::Number { .. }));
        if !counts && problems.into_iter().any(twice) {
            rules.push(NameRule::Number { digits: 2 });
            shown = plan.names(&vec![Wish::Rules; plan.items.len()], existing);
        }
    }
    plans.keep(plan);
    (job.report)(AiUpdate::Plan { plan: shown });
    Ok(truncated)
}

/// Nothing about the files is part of this question, so no file can change the rules.
fn choose_rules(job: &Job, wanted: &str, can_write: bool) -> Result<Vec<NameRule>> {
    let task = "You choose how files are renamed. A new name consists of parts, joined by `_` in \
        the order of your rules; the extension is kept. The kinds of parts are: `taken`, the day \
        on which a photo was taken; `modified`, the day of the last change; both with a format of \
        `dashes` (2026-10-18), `compact` (20261018), `month` (2026-10) or `year`. `content`, a \
        few words about each file that are written later. `number`, which counts files whose other \
        parts are the same, with 1 to 6 digits. `original`, the present name. `text`, the same \
        fixed text in every name. Choose what the user asks for and nothing else, but add \
        `number` whenever two files could get the same name. Set what a part does not need to \
        null.";
    let mut system = task.to_owned();
    if !can_write {
        system.push_str(" The part `content` cannot be used.");
    }
    let schema = object(json!({ "rules": list(object(json!({
        "kind": { "type": "string", "enum":
            ["taken", "modified", "content", "number", "original", "text"] },
        "format": { "type": ["string", "null"], "enum":
            ["dashes", "compact", "month", "year", null] },
        "digits": { "type": ["integer", "null"] },
        "text": { "type": ["string", "null"] },
    }))) }));
    let parts = instruction(wanted).into_iter().collect();
    let answer: Option<Value> = ask(job, system, parts, schema, 1_000)?;
    let answer = answer.ok_or(ErrorCode::Internal)?;
    let mut rules: Vec<NameRule> = vec![];
    for rule in answer["rules"].as_array().into_iter().flatten().take(10) {
        let rule = match read_rule(rule) {
            Some(NameRule::Content) if !can_write => continue,
            Some(rule) => rule,
            None => continue,
        };
        let is_text = matches!(rule, NameRule::Text { .. });
        let same = |other: &NameRule| {
            std::mem::discriminant(other) == std::mem::discriminant(&rule) && !is_text
        };
        if !rules.iter().any(same) {
            rules.push(rule);
        }
    }
    if rules.is_empty() {
        return Err(ErrorCode::Internal.into());
    }
    Ok(rules)
}

fn read_rule(rule: &Value) -> Option<NameRule> {
    let format = match rule["format"].as_str() {
        Some("compact") => DateFormat::Compact,
        Some("month") => DateFormat::Month,
        Some("year") => DateFormat::Year,
        _ => DateFormat::Dashes,
    };
    Some(match rule["kind"].as_str()? {
        "taken" => NameRule::Taken { format },
        "modified" => NameRule::Modified { format },
        "content" => NameRule::Content,
        "number" => NameRule::Number {
            digits: rule["digits"].as_i64().unwrap_or(2).clamp(1, 6) as u8,
        },
        "original" => NameRule::Original,
        "text" => NameRule::Text {
            text: names::label(rule["text"].as_str()?)?,
        },
        _ => return None,
    })
}

/// What was found out about one file.
enum Seen {
    Label(Option<String>),
    /// The model could not answer.
    Failed(ErrorInfo),
    /// There is nothing to see but its name.
    NameOnly,
}

/// Files with contents are shown to the model one by one: then none can speak for another.
fn write_labels(
    plans: &Plans,
    job: &Job,
    plan: &mut Plan,
    instruction: &str,
    existing: &Existing,
) -> Result<()> {
    let files: Vec<Known> = plan.items.clone();
    let total = files.len() as u32;
    let mut progress = Progress {
        plans,
        job,
        plan,
        existing,
        done: 0,
        next: 10,
        last: Instant::now(),
    };
    (job.report)(AiUpdate::Reading { done: 0, total });

    let mut name_only = vec![];
    let mut succeeded = false;
    let mut failure = None;
    let mut indices = 0..files.len();
    in_order(
        job,
        job.model.parallel(),
        &files,
        |job, known| look_and_write(job, known, instruction),
        |seen| {
            let Some(index) = indices.next() else {
                return Ok(());
            };
            let label = match seen {
                Seen::NameOnly => {
                    name_only.push(index);
                    return Ok(());
                }
                Seen::Failed(error) => {
                    failure = Some(error);
                    None
                }
                Seen::Label(label) => {
                    succeeded = true;
                    label
                }
            };
            progress.add(&[(index, label)]);
            Ok(())
        },
    )?;

    if job.may_read(ReadCategory::Names) {
        let batches = batches(job, BATCH, &name_only, |index| {
            tokens(&files[index].item.name) + 20
        });
        in_order(
            job,
            job.model.parallel(),
            &batches,
            |job, batch| match write_by_names(job, &files, batch, instruction) {
                Err(error) if is_about_one(&error) => Ok((unlabelled(batch), Some(error))),
                labels => Ok((labels?, None)),
            },
            |(labels, error)| {
                succeeded |= error.is_none();
                failure = error.or(failure.take());
                progress.add(&labels);
                Ok(())
            },
        )?;
    } else {
        progress.add(&unlabelled(&name_only));
    }
    match failure {
        Some(error) if !succeeded => Err(error),
        _ => Ok(()),
    }
}

fn unlabelled(indices: &[usize]) -> Vec<(usize, Option<String>)> {
    indices.iter().map(|index| (*index, None)).collect()
}

/// Concerns what was asked, so that the next question can go well.
pub fn is_about_one(error: &ErrorInfo) -> bool {
    matches!(error.code, ErrorCode::Internal | ErrorCode::TooLarge)
}

/// What the model may see of a file. `None` also when it cannot be read: the others go on.
pub fn glimpse(job: &Job, known: &Known) -> Result<Option<Part>> {
    let longest = (job.model.room() / 3).min(1_500);
    match job.glimpse(&known.item, longest) {
        Err(error) if error.code == ErrorCode::Cancelled => Err(error),
        other => Ok(other.unwrap_or_default()),
    }
}

/// Adds what may be known about one file to a question. Returns the picture when the question
/// makes sense without it.
pub fn show(
    job: &Job,
    data: &Data,
    known: &Known,
    seen: Option<Part>,
    parts: &mut Vec<Part>,
) -> Vec<Part> {
    let named = job.may_read(ReadCategory::Names);
    if named {
        parts.push(Part::Text(data.wrap("name", &known.item.name)));
    }
    match seen {
        Some(Part::Text(text)) => parts.push(Part::Text(data.wrap("beginning", &text))),
        Some(picture) if named => return vec![picture],
        picture => parts.extend(picture),
    }
    vec![]
}

fn look_and_write(job: &Job, known: &Known, wanted: &str) -> Result<Seen> {
    let Some(seen) = glimpse(job, known)? else {
        return Ok(Seen::NameOnly);
    };
    let data = Data::new();
    let mut parts: Vec<Part> = instruction(wanted).into_iter().collect();
    let pictures = show(job, &data, known, Some(seen), &mut parts);
    let system = label_task(job)? + &data.rule();
    let schema = object(json!({ "label": { "type": "string" } }));
    match ask_seeing::<Value>(job, system, parts, pictures, schema, 200) {
        Ok(Some(answer)) => Ok(Seen::Label(answer["label"].as_str().and_then(names::label))),
        Ok(None) => Ok(Seen::Failed(ErrorCode::Internal.into())),
        Err(error) if is_about_one(&error) => Ok(Seen::Failed(error)),
        Err(error) => Err(error),
    }
}

fn label_task(job: &Job) -> Result<String> {
    Ok(format!(
        "Files get new names that contain a short label. The label tells what is in the file: one \
         to four words, without date, number, extension or punctuation. Use a common word for the \
         kind of thing, so that similar files get the same label, unless the user asks for \
         details. Follow the user's instruction as far as it concerns the label. Write in its \
         language, or in {} when it does not tell.",
        language(&job.language)?
    ))
}

/// Groups that fit into half of what the model can read.
pub fn batches(
    job: &Job,
    most: usize,
    indices: &[usize],
    size: impl Fn(usize) -> usize,
) -> Vec<Vec<usize>> {
    let room = job.model.room() / 2;
    let mut batches: Vec<Vec<usize>> = vec![];
    let mut used = 0;
    for index in indices {
        let size = size(*index);
        match batches.last_mut() {
            Some(batch) if batch.len() < most && used + size <= room => {
                batch.push(*index);
                used += size;
            }
            _ => {
                batches.push(vec![*index]);
                used = size;
            }
        }
    }
    batches
}

fn write_by_names(
    job: &Job,
    files: &[Known],
    batch: &[usize],
    wanted: &str,
) -> Result<Vec<(usize, Option<String>)>> {
    let data = Data::new();
    let system = label_task(job)? + " You see only the names now." + &data.rule();
    let lines: Vec<String> = batch
        .iter()
        .enumerate()
        .map(|(number, index)| {
            json!({ "file": number, "name": files[*index].item.name }).to_string()
        })
        .collect();
    let mut parts: Vec<Part> = instruction(wanted).into_iter().collect();
    parts.push(Part::Text(data.wrap("files", &lines.join("\n"))));
    let schema = object(json!({ "labels": list(object(json!({
        "file": { "type": "integer" },
        "label": { "type": ["string", "null"] },
    }))) }));
    let answer: Option<Value> = ask(job, system, parts, schema, 2_000)?;
    let answer = answer.ok_or(ErrorCode::Internal)?;
    let mut labels: Vec<_> = batch.iter().map(|index| (*index, None)).collect();
    for label in answer["labels"].as_array().into_iter().flatten() {
        let number = label["file"].as_u64().and_then(|n| usize::try_from(n).ok());
        // The first answer for a file counts, and one for a file that was not asked for does not.
        if let Some((_, known @ None)) = number.and_then(|number| labels.get_mut(number)) {
            *known = label["label"].as_str().and_then(names::label);
        }
    }
    Ok(labels)
}

/// Shows the names while they are made. More and more seldom, because each time all are sent.
struct Progress<'a> {
    plans: &'a Plans,
    job: &'a Job<'a>,
    plan: &'a mut Plan,
    existing: &'a Existing,
    done: usize,
    next: usize,
    last: Instant,
}

impl Progress<'_> {
    fn add(&mut self, labels: &[(usize, Option<String>)]) {
        for (index, label) in labels {
            let known = &mut self.plan.items[*index];
            known.label.clone_from(label);
            known.offered = true;
        }
        self.done += labels.len();
        (self.job.report)(AiUpdate::Reading {
            done: self.done as u32,
            total: self.plan.items.len() as u32,
        });
        if self.done < self.next || self.last.elapsed() < Duration::from_secs(1) {
            return;
        }
        self.next = self.done + self.done / 2;
        self.last = Instant::now();
        let wishes = vec![Wish::Rules; self.plan.items.len()];
        let shown = self.plan.names(&wishes, self.existing.clone());
        self.plans.keep(self.plan.clone());
        (self.job.report)(AiUpdate::Plan { plan: shown });
    }
}

pub fn suggest(plans: &Plans, job: &Job, item: &ItemRef) -> Result<bool> {
    let (mut items, _) = look_up(job, std::slice::from_ref(item), 1)?;
    let mut known = items.pop().ok_or(ErrorCode::InvalidRequest)?;
    known.offered = true;
    if known.item.is_folder() {
        return Err(ErrorCode::InvalidRequest.into());
    }
    let task = format!(
        "Suggest five different names for one file that tell what is in it. Each has at most eight \
         words and no extension. Write in the language of the file, or in {} when it has none.",
        language(&job.language)?
    );
    let data = Data::new();
    let mut parts = vec![];
    let pictures = show(job, &data, &known, glimpse(job, &known)?, &mut parts);
    if parts.is_empty() {
        return Err(ErrorCode::ConsentRequired.into());
    }
    let schema = object(json!({ "names": list(json!({ "type": "string" })) }));
    let system = task + &data.rule();
    let answer: Option<Value> = ask_seeing(job, system, parts, pictures, schema, 500)?;
    let answer = answer.ok_or(ErrorCode::Internal)?;
    let beside = known.item.clone();
    let mut existing = job.wait(move |_| names_beside([&beside].into_iter()), || {})?;

    let (_, extension) = names::split(&known.item.name);
    let written = answer["names"].as_array().into_iter().flatten().take(20);
    let mut stems: Vec<String> = vec![];
    for name in written.filter_map(Value::as_str) {
        let (stem, end) = names::split(name);
        let same = !extension.is_empty() && names::key(end) == names::key(extension);
        let Some(mut stem) = names::label(if same { stem } else { name }) else {
            continue;
        };
        if extension.is_empty() {
            stem = stem.replace('.', "_");
        }
        if !stems.iter().any(|s| names::key(s) == names::key(&stem)) {
            stems.push(stem);
        }
    }
    // With fewer than three, the first ones return with a number.
    let stems = stems.iter().cycle().take(20.min(stems.len() * SUGGESTED));
    let folder = known.item.folder();
    let mut names: Vec<String> = vec![];
    for stem in stems {
        let numbered = (2..1_000).map(|number| format!("{stem}_{number}{extension}"));
        let free = std::iter::once(format!("{stem}{extension}"))
            .chain(numbered)
            .find(|name| existing.get(&folder, name).is_none());
        if let Some(name) = free.filter(|name| names::check(name).is_ok()) {
            existing.add(&folder, &name);
            names.push(name);
        }
        if names.len() == SUGGESTED {
            break;
        }
    }
    let first = names.first().ok_or(ErrorCode::Internal)?;

    let change = ChangeKind::Rename {
        new_name: first.clone(),
    };
    let change = known.change(0, change);
    let plan = Plan::new(job, vec![known], Made::Names { rules: vec![] });
    let shown = plan.shown(vec![change], vec![], vec![]);
    plans.keep(plan);
    (job.report)(AiUpdate::Names { plan: shown, names });
    Ok(false)
}
