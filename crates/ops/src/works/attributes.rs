use super::{GROUP, count_one, expect, walk};
use crate::disk::Facts;
use crate::effects::Effect;
use crate::names::key;
use crate::paths::{failed, shown};
use crate::rename::rename;
use crate::transfer::{Conflicts, Phase};
use crate::work::{Tools, Work, take_chosen};
use gf_contracts::{ErrorCode, ErrorInfo};
use gf_runtime::Result;
use std::path::{Path, PathBuf};

const READ_ONLY: u32 = 0x1;
const HIDDEN: u32 = 0x2;

/// Sets or clears attributes. Read-only is for files alone: on a folder it protects nothing, and
/// marks one that has a special icon or name.
pub struct SetAttributes {
    /// With everything inside, when the second value says so.
    items: Vec<(PathBuf, bool)>,
    /// For the only item, as long as it does not have it.
    new_name: Option<String>,
    read_only: Option<bool>,
    hidden: Option<bool>,
}

struct Change {
    path: PathBuf,
    facts: Facts,
    after: u32,
}

impl SetAttributes {
    pub fn new(
        items: Vec<PathBuf>,
        read_only: Option<bool>,
        hidden: Option<bool>,
        recursive: bool,
    ) -> Self {
        // Those inside others would be changed twice.
        let items = if recursive {
            super::outermost(items)
        } else {
            items
        };
        Self {
            items: items.into_iter().map(|item| (item, recursive)).collect(),
            new_name: None,
            read_only,
            hidden,
        }
    }

    /// Also gives the only item another name, before anything else.
    pub fn renaming(self, new_name: Option<String>) -> Result<Self> {
        if new_name.is_some() && self.items.len() != 1 {
            return Err(ErrorCode::InvalidRequest.into());
        }
        Ok(Self { new_name, ..self })
    }

    fn rename(&mut self, tools: &Tools<'_>) -> Result<Vec<ErrorInfo>> {
        let (Some(name), Some((path, _))) = (&self.new_name, self.items.first_mut()) else {
            return Ok(vec![]);
        };
        let new = path.with_file_name(name);
        let before = tools.disk.facts(path).ok();
        // Nobody is asked: when the name is taken, the item stays as it is.
        let conflicts = Conflicts::leaving();
        let mut errors = rename(vec![(path.clone(), name.clone())]).run(&Tools {
            conflicts: &conflicts,
            ..*tools
        })?;
        let is_other = key(path.as_os_str()) != key(new.as_os_str());
        let stays = |now: Facts| before.is_some_and(|before| now.is_same_item(&before));
        if errors.is_empty() && is_other && tools.disk.facts(path).is_ok_and(stays) {
            errors.push(ErrorInfo::new(ErrorCode::AlreadyExists).at(shown(&new)));
        }
        if errors.is_empty() {
            *path = new;
            self.new_name = None;
        }
        Ok(errors)
    }

    fn after(&self, before: u32, folder: bool) -> u32 {
        let wanted = [
            (READ_ONLY, self.read_only.filter(|_| !folder)),
            (HIDDEN, self.hidden),
        ];
        wanted
            .into_iter()
            .fold(before, |attributes, (bit, wish)| match wish {
                Some(true) => attributes | bit,
                Some(false) => attributes & !bit,
                None => attributes,
            })
    }

    fn apply(
        &mut self,
        tools: &Tools<'_>,
        changes: Vec<Change>,
        errors: &mut Vec<ErrorInfo>,
    ) -> Result<()> {
        let effect = |change: &Change| Effect::Attributes {
            path: change.path.clone(),
            before: change.facts.attributes,
            after: change.after,
        };
        let announced: Vec<_> = changes.iter().map(|c| (effect(c), None)).collect();
        let ids = tools.recorder.announce(&announced)?;
        let mut settled = vec![];
        for (change, id) in changes.into_iter().zip(ids) {
            let result = tools.control.check().and_then(|()| {
                tools.watch.current(&change.path);
                let Change { path, facts, after } = &change;
                tools.disk.set_attributes_judged(path, facts, *after)
            });
            settled.push((id, result.is_ok().then(|| effect(&change))));
            match result {
                Err(error) if error.code == ErrorCode::Cancelled => {}
                Err(error) => {
                    errors.push(error);
                    self.items.push((change.path, false));
                    tools.control.finished_item();
                }
                Ok(()) => tools.control.finished_item(),
            }
        }
        let _ = tools.recorder.settle(&settled);
        tools.control.check()
    }
}

impl Work for SetAttributes {
    fn run(&mut self, tools: &Tools<'_>) -> Result<Vec<ErrorInfo>> {
        let errors = self.rename(tools)?;
        if !errors.is_empty() || (self.read_only, self.hidden) == (None, None) {
            return Ok(errors);
        }
        let all = self.items.clone();
        self.change(tools).inspect_err(|_| {
            // Those that have the attributes already are passed over the next time.
            self.items = all;
        })
    }

    fn split(&mut self, chosen: &[usize]) -> Option<Box<dyn Work>> {
        if self.new_name.is_some() {
            return None;
        }
        Some(Box::new(Self {
            items: take_chosen(&mut self.items, chosen),
            new_name: None,
            ..*self
        }))
    }
}

impl SetAttributes {
    fn change(&mut self, tools: &Tools<'_>) -> Result<Vec<ErrorInfo>> {
        let Tools { disk, control, .. } = *tools;
        let mut errors = vec![];
        let mut found = vec![];
        tools.watch.phase(Phase::Preparing);
        for (item, deep) in std::mem::take(&mut self.items) {
            match disk.facts(&item) {
                Ok(facts) if deep => {
                    expect(tools, &item, &facts, |_| 0)?;
                    found.push((item, facts, true));
                }
                Ok(facts) => {
                    tools.watch.total(1, 0);
                    found.push((item, facts, false));
                }
                Err(e) => {
                    count_one(tools);
                    errors.push(failed(&e, &item));
                    self.items.push((item, deep));
                }
            }
        }
        tools.watch.phase(Phase::Running);
        let mut changes = vec![];
        for (item, facts, deep) in found {
            let mut problems = vec![];
            let mut each = |path: &Path, facts: &Facts| {
                let after = self.after(facts.attributes, facts.is_folder());
                if after == facts.attributes {
                    control.finished_item();
                    return Ok(());
                }
                changes.push(Change {
                    path: path.to_owned(),
                    facts: *facts,
                    after,
                });
                if changes.len() < GROUP {
                    return Ok(());
                }
                self.apply(tools, std::mem::take(&mut changes), &mut problems)
            };
            let unread = if deep {
                walk(tools, &item, &facts, &mut each)?
            } else {
                each(&item, &facts)?;
                vec![]
            };
            errors.extend(problems);
            for (folder, error) in unread {
                errors.push(error);
                self.items.push((folder, true));
            }
        }
        if !changes.is_empty() {
            self.apply(tools, changes, &mut errors)?;
        }
        control.check()?;
        Ok(errors)
    }
}
