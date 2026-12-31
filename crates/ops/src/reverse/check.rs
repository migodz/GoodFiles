//! Compares the effects of an operation with the disk before they are taken back.

use crate::arrange::{Relocation, contradictions};
use crate::disk::Facts;
use crate::effects::{Effect, Stamp};
use crate::look::Look;
use crate::names::{folders, key};
use crate::paths::{failed, from_text, shown};
use crate::room::aside;
use crate::stamp::{stamp_of, stamp_without};
use crate::work::Tools;
use gf_contracts::{ErrorCode, ErrorInfo};
use gf_runtime::Result;
use std::collections::{HashMap, HashSet};
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

/// Moves of folders whose old folders exist, with what takes their place, see [`parts`].
pub type Merges = Vec<(u64, Vec<Effect>)>;

/// Effects that are not taken back, by their numbers, and the paths that they leave alone. `None`
/// for one that is only about what is gone.
pub type Stays = HashMap<u64, Option<PathBuf>>;

/// Finds the items that took the place of others which cannot come back: those were replaced for
/// good, or have left the recycle bin since.
pub fn settled(tools: &Tools<'_>, effects: &[(u64, Effect)]) -> Result<Stays> {
    let arrival = |effect: &Effect| match effect {
        Effect::Created { path, .. } | Effect::Moved { to: path, .. } => Some(path.clone()),
        _ => None,
    };
    let mut stays = Stays::new();
    let mut lost = HashSet::new();
    let mut replaced = HashMap::new();
    let mut moves = HashMap::new();
    for (id, effect) in effects {
        match effect {
            Effect::Moved { from, to, .. } => {
                moves.insert(key(to.as_os_str()), &**from);
            }
            Effect::Replaced { path } => {
                stays.insert(*id, Some(path.clone()));
                lost.insert(key(path.as_os_str()));
            }
            Effect::Recycled { path, bin } => {
                replaced.insert(key(path.as_os_str()), (*id, bin));
            }
            _ => {}
        }
    }
    if !replaced.is_empty() {
        for path in effects.iter().filter_map(|(_, effect)| arrival(effect)) {
            tools.control.check()?;
            let at = key(path.as_os_str());
            // The folder around it may have come with the same operation.
            let before = || key(before(&moves, &path).as_os_str());
            let found = replaced.get(&at).or_else(|| replaced.get(&before()));
            if let Some((id, bin)) = found
                && (bin.as_os_str().is_empty() || is_gone(tools, bin, &path)?)
            {
                stays.insert(*id, None);
                lost.insert(at);
            }
        }
    }
    if lost.is_empty() {
        return Ok(stays);
    }
    // What was replaced for good in a later attempt can have been brought by the first one.
    let mut told: HashSet<Vec<u16>> = HashSet::new();
    told.extend(stays.values().flatten().map(|path| key(path.as_os_str())));
    for (id, effect) in effects {
        if let Some(path) = arrival(effect) {
            let at = key(path.as_os_str());
            if lost.contains(&at) {
                stays.insert(*id, told.insert(at).then_some(path));
            }
        }
    }
    Ok(stays)
}

/// Whether an item has left the recycle bin for good, whose place `new` has now. Nothing is
/// decided when that is gone as well: another drive can have the letter.
fn is_gone(tools: &Tools<'_>, bin: &Path, new: &Path) -> Result<bool> {
    let missing = |path: &Path| match tools.disk.facts(path) {
        Ok(_) => Ok(false),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(true),
        Err(e) => Err(failed(&e, new)),
    };
    if !missing(bin)? {
        return Ok(false);
    }
    if !missing(&aside(bin))? {
        return Err(ErrorInfo::new(ErrorCode::InUse).at(shown(new)));
    }
    if !is_connected(tools, bin) {
        return Err(ErrorInfo::new(ErrorCode::Offline).at(shown(new)));
    }
    Ok(!missing(new)?)
}

fn is_connected(tools: &Tools<'_>, path: &Path) -> bool {
    let root = path.ancestors().last().unwrap_or(path);
    tools.disk.facts(root).is_ok()
}

/// On a drive that is not there nothing is as it was, which does not mean that it was changed.
pub fn unless_away(tools: &Tools<'_>, error: ErrorInfo) -> ErrorInfo {
    let path = error.path.as_deref().map(from_text);
    match path {
        Some(Ok(path)) if error.code == ErrorCode::Changed && !is_connected(tools, &path) => {
            ErrorInfo {
                code: ErrorCode::Offline,
                ..error
            }
        }
        _ => error,
    }
}

/// Notes in the journal which items stay. Returns how many. `effects` has the rest then; after an
/// error it says what the journal says.
pub fn leave(tools: &Tools<'_>, effects: &mut Vec<(u64, Effect)>, stays: &Stays) -> Result<u64> {
    let mut count = 0;
    let mut left = std::mem::take(effects).into_iter();
    while let Some((id, effect)) = left.next() {
        let Some(path) = stays.get(&id) else {
            effects.push((id, effect));
            continue;
        };
        count += u64::from(path.is_some());
        if matches!(effect, Effect::Replaced { .. }) {
            continue;
        }
        let replaced = path
            .iter()
            .map(|path| Effect::Replaced { path: path.clone() });
        let replaced: Vec<_> = replaced.collect();
        if let Err(error) = tools.recorder.refine(id, &replaced) {
            effects.push((id, effect));
            effects.extend(left);
            return Err(error);
        }
    }
    Ok(count)
}

struct Check<'a, 't> {
    tools: &'a Tools<'t>,
    look: Look<'a>,
    /// Keys of what the operation brought, which leaves now.
    leaving: HashSet<Vec<u16>>,
    /// Keys of what it took away, which comes back.
    returning: HashSet<Vec<u16>>,
    /// Old paths of what moved, by the keys of the new ones.
    moves: HashMap<Vec<u16>, &'a Path>,
    /// Folders in which something can come back.
    folders: HashMap<PathBuf, bool>,
}

/// Fails with `changed` and the path when something is no longer as the operation left it, or
/// when an item cannot come back.
pub fn check(tools: &Tools<'_>, effects: &[(u64, Effect)]) -> Result<Merges> {
    let mut moves = HashMap::new();
    let mut leaving = HashSet::new();
    let mut returning = HashSet::new();
    let mut paths = vec![];
    for (_, effect) in effects {
        let (new, old) = match effect {
            Effect::Created { path, .. } => (Some(path), None),
            Effect::Moved { from, to, .. } => {
                moves.insert(key(to.as_os_str()), &**from);
                (Some(to), Some(from))
            }
            Effect::Recycled { path, .. } | Effect::FolderRemoved { path, .. } => {
                (None, Some(path))
            }
            Effect::Attributes { path, .. } => {
                paths.push(&**path);
                (None, None)
            }
            Effect::Replaced { .. } => (None, None),
        };
        leaving.extend(new.map(|path| key(path.as_os_str())));
        returning.extend(old.map(|path| key(path.as_os_str())));
        paths.extend(new.into_iter().chain(old).map(PathBuf::as_path));
    }
    if let Some(error) = impossible(effects) {
        return Err(error);
    }
    let mut check = Check {
        tools,
        look: Look::new(tools.disk, paths.into_iter()),
        leaving,
        returning,
        moves,
        folders: HashMap::new(),
    };
    let mut merges = vec![];
    for (id, effect) in effects {
        tools.control.check()?;
        merges.extend(check.effect(effect)?.map(|parts| (*id, parts)));
    }
    Ok(merges)
}

/// Why the moves cannot be taken back together, as after a crash in the middle of an exchange
/// between drives, for which there are two moves of one item. That is refused rather than
/// guessed.
fn impossible(effects: &[(u64, Effect)]) -> Option<ErrorInfo> {
    let mut moves = vec![];
    let mut folders = vec![];
    for (_, effect) in effects {
        match effect {
            Effect::Moved { from, to, .. } => moves.push(Relocation {
                from: to.clone(),
                to: from.clone(),
            }),
            Effect::FolderRemoved { path, .. } => folders.push(&**path),
            _ => {}
        }
    }
    let back: HashSet<&Path> = moves.iter().map(|m| &*m.to).collect();
    folders.retain(|folder| !back.contains(folder));
    let error = contradictions(&folders, &moves).into_iter().next()?;
    Some(ErrorInfo {
        code: ErrorCode::Changed,
        ..error
    })
}

/// Exchanges effects for their parts, in the journal, too.
pub fn split(tools: &Tools<'_>, effects: &mut Vec<(u64, Effect)>, merges: Merges) -> Result<()> {
    for (id, parts) in merges {
        let ids = tools.recorder.refine(id, &parts)?;
        effects.retain(|(other, _)| *other != id);
        effects.extend(ids.into_iter().zip(parts));
    }
    Ok(())
}

impl Check<'_, '_> {
    fn effect(&mut self, effect: &Effect) -> Result<Option<Vec<Effect>>> {
        match effect {
            Effect::Created { path, stamp, .. } => self.unchanged(path, stamp, true)?,
            Effect::Moved { from, to, stamp } => {
                self.unchanged(to, stamp, stamp.items > 1)?;
                self.has_folder(from)?;
                if !self.is_free(from) {
                    return self.parts(from, to).map(Some);
                }
            }
            Effect::Recycled { path, bin } => {
                let path = &self.origin(path);
                self.has_folder(path)?;
                // Gone for good, or restored in another way.
                if bin.as_os_str().is_empty() {
                    return Err(changed(path));
                }
                if let Err(e) = self.tools.disk.facts(bin) {
                    let kept = || self.tools.disk.facts(&aside(bin)).is_ok();
                    return Err(match e.kind() {
                        ErrorKind::NotFound if kept() => {
                            ErrorInfo::new(ErrorCode::InUse).at(shown(path))
                        }
                        _ => gone(&e, path),
                    });
                }
                if !self.is_free(path) {
                    return Err(changed(path));
                }
            }
            Effect::FolderRemoved { path, .. } => {
                self.has_folder(path)?;
                let there = self.look.facts(path);
                if !self.is_free(path) && !there.is_ok_and(|facts| facts.is_folder()) {
                    return Err(changed(path));
                }
            }
            Effect::Attributes {
                path,
                before,
                after,
            } => {
                let facts = self.look.facts(path).map_err(|e| gone(&e, path))?;
                if (facts.attributes ^ after) & (before ^ after) != 0 {
                    return Err(changed(path));
                }
            }
            Effect::Replaced { .. } => {}
        }
        Ok(None)
    }

    /// `whole` compares what is in a folder, too.
    fn unchanged(&mut self, path: &Path, stamp: &Stamp, whole: bool) -> Result<()> {
        let own = |facts: &Facts| Stamp::of(Path::new(""), facts);
        let mut facts = self.look.facts(path).map_err(|e| gone(&e, path))?;
        if !facts.is_folder() && own(&facts) != *stamp {
            // The folder can be behind with what it says about its files.
            facts = self.tools.disk.facts(path).map_err(|e| gone(&e, path))?;
        }
        let found = if facts.is_folder() && whole {
            let mut go_on = || self.tools.control.check();
            let found = stamp_without(self.tools.disk, path, &self.leaving, &mut go_on);
            found.map_err(|error| match error.code {
                ErrorCode::NotFound => changed(path),
                _ => error,
            })?
        } else {
            own(&facts)
        };
        if found == *stamp {
            Ok(())
        } else {
            Err(changed(path))
        }
    }

    /// Whether the name will be free once everything has left.
    fn is_free(&mut self, path: &Path) -> bool {
        let own = key(path.as_os_str());
        let leaves = self.leaving.contains(&own)
            || folders(&own).any(|folder| self.leaving.contains(folder));
        leaves || !self.look.is_taken(path)
    }

    /// The old path of an item that was recycled from a folder to which it had come with this
    /// operation.
    fn origin(&self, path: &Path) -> PathBuf {
        before(&self.moves, path)
    }

    /// Fails when the folder of an old path neither exists nor comes back.
    fn has_folder(&mut self, path: &Path) -> Result<()> {
        let folder = path.parent().unwrap_or(path);
        let known = self.folders.get(folder).copied();
        let there = known.unwrap_or_else(|| {
            let returns = |above: &Path| self.returning.contains(&key(above.as_os_str()));
            let leaves = || self.leaving.contains(&key(folder.as_os_str()));
            let there = folder.ancestors().any(returns)
                || (!leaves() && self.tools.disk.facts(folder).is_ok());
            self.folders.insert(folder.to_owned(), there);
            there
        });
        if there { Ok(()) } else { Err(changed(path)) }
    }

    /// For a folder of which something stayed behind, or whose old folder is there again: what
    /// is in it goes back item by item. As effects of the operation this is a new folder into
    /// which the items were moved. A file that is in both places is a copy.
    fn parts(&self, from: &Path, to: &Path) -> Result<Vec<Effect>> {
        let disk = self.tools.disk;
        let facts = |path| disk.facts(path).map_err(|e| failed(&e, path));
        // The original could not be deleted, or it is there again since a crash.
        let copy = |from: PathBuf, to: PathBuf| {
            let stamp = stamp_of(disk, &to, &mut || self.tools.control.check())?;
            Ok(Effect::Created {
                path: to,
                source: Some(from),
                stamp,
            })
        };
        let (old, new) = (facts(from)?, facts(to)?);
        if !old.same_state(&new) {
            return Err(changed(from));
        }
        if !old.is_folder() {
            return copy(from.to_owned(), to.to_owned()).map(|copy| vec![copy]);
        }
        let mut parts = vec![];
        let mut open = vec![(from.to_owned(), to.to_owned())];
        while let Some((from, to)) = open.pop() {
            self.tools.control.check()?;
            let list = |folder| disk.list(folder).map_err(|e| failed(&e, folder));
            let taken: HashMap<Vec<u16>, Facts> = list(&from)?
                .into_iter()
                .map(|(name, facts)| (key(&name), facts))
                .collect();
            parts.push(Effect::Created {
                path: to.clone(),
                source: None,
                stamp: Stamp::empty_folder(),
            });
            for (name, facts) in list(&to)? {
                let (old, new) = (from.join(&name), to.join(&name));
                if self.leaving.contains(&key(new.as_os_str())) {
                    // Has an effect of its own.
                    continue;
                }
                match taken.get(&key(&name)) {
                    None => parts.push(Effect::Moved {
                        from: old,
                        to: new,
                        stamp: Stamp::of(Path::new(""), &facts),
                    }),
                    Some(other) if other.is_folder() && facts.is_folder() => open.push((old, new)),
                    Some(other) if other.same_state(&facts) => parts.push(copy(old, new)?),
                    Some(_) => return Err(changed(&old)),
                }
            }
        }
        Ok(parts)
    }
}

/// The path that something had before a folder around it moved. `moves` are old paths by the keys
/// of the new ones.
fn before(moves: &HashMap<Vec<u16>, &Path>, path: &Path) -> PathBuf {
    let own = key(path.as_os_str());
    let folder = folders(&own)
        .zip(path.ancestors().skip(1))
        .find_map(|(key, folder)| Some((*moves.get(key)?, folder)));
    let old = folder.and_then(|(old, folder)| Some(old.join(path.strip_prefix(folder).ok()?)));
    old.unwrap_or_else(|| path.to_owned())
}

fn changed(path: &Path) -> ErrorInfo {
    ErrorInfo::new(ErrorCode::Changed).at(shown(path))
}

fn gone(error: &std::io::Error, path: &Path) -> ErrorInfo {
    if error.kind() == ErrorKind::NotFound {
        changed(path)
    } else {
        failed(error, path)
    }
}
