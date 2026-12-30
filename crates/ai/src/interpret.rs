//! Which command does what the user describes.

use crate::asking::{ask, language, object};
use crate::job::Job;
use crate::model::Part;
use gf_contracts::ai::{AiCommand, AiUpdate};
use gf_contracts::{ErrorCode, FileKind, ItemRef};
use gf_runtime::Result;
use serde::Deserialize;
use serde_json::json;
use std::collections::BTreeMap;

struct Offer {
    name: &'static str,
    does: &'static str,
    command: AiCommand,
}

pub fn interpret(job: &Job, description: &str, items: &[ItemRef]) -> Result<bool> {
    let mut kinds = vec![];
    for item in items {
        job.cancel.check()?;
        kinds.push(job.item(item)?.kind);
    }
    let offers = offers(&kinds);
    let mut system = String::from(
        "The user of a file manager describes what they want to do. Choose the one command that \
         does it:\n",
    );
    for offer in &offers {
        system.push_str(&format!("{}: {}\n", offer.name, offer.does));
    }
    system.push_str(
        "none: anything else, in particular deleting, copying, sending, opening or converting \
         files, or several different things at once\n\
         Set target to the language to translate into as a BCP 47 tag, such as en or zh-CN, if \
         the user names one, and otherwise to null.",
    );
    let names: Vec<_> = offers
        .iter()
        .map(|offer| offer.name)
        .chain(["none"])
        .collect();
    #[derive(Deserialize)]
    struct Answer {
        command: String,
        target: Option<String>,
    }
    let schema = object(json!({
        "command": {"type": "string", "enum": names},
        "target": {"type": ["string", "null"]},
    }));
    let parts = vec![Part::Text(format!(
        "Selected: {}.\nWhat the user wants: {description}",
        selected(&kinds)
    ))];
    let answer = ask::<Answer>(job, system, parts, schema, 200)?.ok_or(ErrorCode::Internal)?;
    let chosen = offers
        .into_iter()
        .find(|offer| offer.name == answer.command);
    let command = chosen.map(|offer| match offer.command {
        AiCommand::Translate { .. } => AiCommand::Translate {
            target: answer.target.filter(|tag| language(tag).is_ok()),
        },
        command => command,
    });
    (job.report)(AiUpdate::Command { command });
    Ok(false)
}

pub fn has_text(kind: FileKind) -> bool {
    matches!(
        kind,
        FileKind::Document
            | FileKind::Spreadsheet
            | FileKind::Presentation
            | FileKind::Pdf
            | FileKind::Text
            | FileKind::Code
    )
}

/// The commands that can be applied to items of these kinds, as in the menu "AI 操作".
fn offers(kinds: &[FileKind]) -> Vec<Offer> {
    let folders = kinds.contains(&FileKind::Folder);
    let files = !kinds.is_empty() && !folders;
    let one_file = files && kinds.len() == 1;
    let one_document = one_file && has_text(kinds[0]);
    let translate = AiCommand::Translate { target: None };
    let all = [
        (
            true,
            "find",
            "search for files that fit a description",
            AiCommand::Find,
        ),
        (
            !one_file,
            "organise",
            "sort the selected items, or the files of the folder, into folders",
            AiCommand::Organise,
        ),
        (
            files && !one_file,
            "rename",
            "give the selected files new names by a rule or by their content",
            AiCommand::Rename,
        ),
        (
            one_file,
            "suggestNames",
            "propose better names for the selected file",
            AiCommand::SuggestNames,
        ),
        (
            one_file,
            "findSimilar",
            "find files that resemble the selected file",
            AiCommand::FindSimilar,
        ),
        (
            one_document,
            "summarise",
            "summarise the selected document or answer what it is about",
            AiCommand::Summarise,
        ),
        (
            one_document,
            "translate",
            "translate the selected document",
            translate,
        ),
        (
            one_document,
            "extractTables",
            "take the tables out of the selected document",
            AiCommand::ExtractTables,
        ),
    ];
    all.into_iter()
        .filter(|(applies, ..)| *applies)
        .map(|(_, name, does, command)| Offer {
            name,
            does,
            command,
        })
        .collect()
}

/// Only how many of which kind: names need the consent of the user.
fn selected(kinds: &[FileKind]) -> String {
    let mut counts = BTreeMap::new();
    for kind in kinds {
        *counts.entry(kind_name(*kind)).or_insert(0) += 1;
    }
    if counts.is_empty() {
        return "nothing".into();
    }
    let counts: Vec<_> = counts
        .iter()
        .map(|(kind, n)| format!("{n} × {kind}"))
        .collect();
    counts.join(", ")
}

pub fn kind_name(kind: FileKind) -> &'static str {
    match kind {
        FileKind::Folder => "folder",
        FileKind::Other => "other",
        FileKind::Image => "image",
        FileKind::Video => "video",
        FileKind::Audio => "audio",
        FileKind::Document => "document",
        FileKind::Spreadsheet => "spreadsheet",
        FileKind::Presentation => "presentation",
        FileKind::Pdf => "pdf",
        FileKind::Text => "text",
        FileKind::Code => "code",
        FileKind::Archive => "archive",
        FileKind::Font => "font",
        FileKind::Design => "design",
        FileKind::Application => "application",
        FileKind::Shortcut => "shortcut",
    }
}

#[cfg(test)]
#[path = "interpret_tests.rs"]
mod tests;
