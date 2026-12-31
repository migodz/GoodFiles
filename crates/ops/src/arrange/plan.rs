//! The order in which moves that concern each other can be made one by one.
//!
//! Every move has two sides, an item leaves its old name and arrives at the new one, and there
//! are rules between the sides of different moves:
//!
//! - what is inside a folder leaves before the folder does;
//! - an item arrives after what had its name, or the name of a folder above it, left;
//! - an item arrives after the folder in which it arrives.
//!
//! An order in which everything leaves before anything arrives fulfils all of them. So where
//! the rules go round in a circle, as when two files exchange their names, one item leaves
//! early and waits under a temporary name.

use crate::names::folders;
use std::collections::{HashMap, VecDeque};

/// The numbers are positions in the lists of [`Plan::new`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    /// The whole move at once.
    Go(usize),
    Leave(usize),
    Arrive(usize),
    Create(usize),
    Remove(usize),
}

/// Keys of the old and the new path.
pub struct Keys {
    pub from: Vec<u16>,
    pub to: Vec<u16>,
}

pub struct Plan {
    pub steps: Vec<Step>,
    /// For each event the ones that must come first. That an item leaves before it arrives is
    /// left out.
    before: Vec<Vec<u32>>,
    after: Vec<Vec<u32>>,
    moves: usize,
    creates: usize,
}

/// What the folders above an item mean for it.
#[derive(Clone, Copy, Default)]
struct Above {
    /// The innermost folder that leaves.
    leaves: Option<u32>,
    /// The outermost one; it leaves after all others.
    leaves_last: Option<u32>,
    /// The innermost folder that arrives; it arrives after all others.
    arrives: Option<u32>,
}

impl Plan {
    /// `creates` are the keys of new folders, by their final paths, `removes` those of empty
    /// folders that disappear, by their old ones. `wait` tells which moves can wait under a
    /// temporary name without trouble. No two moves may have the same old path.
    pub fn new(
        moves: &[Keys],
        creates: &[Vec<u16>],
        removes: &[Vec<u16>],
        wait: impl Fn(usize) -> bool,
    ) -> Self {
        let events = 2 * moves.len() + creates.len() + removes.len();
        let mut plan = Self {
            steps: Vec::with_capacity(moves.len() + creates.len() + removes.len()),
            before: vec![vec![]; events],
            after: vec![vec![]; events],
            moves: moves.len(),
            creates: creates.len(),
        };
        plan.connect(moves, creates, removes);
        plan.sort(wait);
        plan
    }

    pub fn leave(&self, index: usize) -> usize {
        index
    }

    pub fn arrive(&self, index: usize) -> usize {
        self.moves + index
    }

    pub fn create(&self, index: usize) -> usize {
        2 * self.moves + index
    }

    pub fn remove(&self, index: usize) -> usize {
        2 * self.moves + self.creates + index
    }

    /// What must come before an event, except that an item leaves before it arrives.
    pub fn before(&self, event: usize) -> impl Iterator<Item = usize> {
        self.before[event].iter().map(|before| *before as usize)
    }

    /// What waits for an event, with the same exception.
    pub fn after(&self, event: usize) -> impl Iterator<Item = usize> {
        self.after[event].iter().map(|after| *after as usize)
    }

    /// Whether nothing else has to wait for a move.
    pub fn is_last(&self, index: usize) -> bool {
        self.after[self.leave(index)].is_empty() && self.after[self.arrive(index)].is_empty()
    }

    fn connect(&mut self, moves: &[Keys], creates: &[Vec<u16>], removes: &[Vec<u16>]) {
        let mut names = Names::default();
        for (index, keys) in moves.iter().enumerate() {
            names.leaving.insert(&keys.from, self.leave(index) as u32);
        }
        for (index, path) in removes.iter().enumerate() {
            names.leaving.insert(path, self.remove(index) as u32);
        }
        let arrivals = moves.iter().map(|keys| &keys.to).zip(self.moves..);
        let arrivals = arrivals.chain(creates.iter().zip(2 * self.moves..));
        for (path, event) in arrivals.clone() {
            // When several want the name, one comes first and the others find it taken.
            let first = *names.arriving.entry(path).or_insert(event as u32);
            self.connect_two(Some(first), event);
        }
        let leaves = moves.iter().map(|keys| &keys.from).zip(0..);
        let leaves = leaves.chain(removes.iter().zip(2 * self.moves + self.creates..));
        for (path, event) in leaves {
            if let Some(folder) = names.above(path).leaves {
                self.connect_two(Some(event as u32), folder as usize);
            }
        }
        for (path, event) in arrivals {
            let above = names.above(path);
            self.connect_two(above.arrives, event);
            let had_the_name = names.leaving.get(path.as_slice()).copied();
            self.connect_two(above.leaves_last.or(had_the_name), event);
        }
    }

    fn connect_two(&mut self, first: Option<u32>, then: usize) {
        let Some(first) = first else { return };
        let own = (first as usize) < self.moves && first as usize + self.moves == then;
        // A change of the letter case arrives where it leaves.
        if first as usize != then && !own {
            self.before[then].push(first);
            self.after[first as usize].push(then as u32);
        }
    }

    fn sort(&mut self, wait: impl Fn(usize) -> bool) {
        let arrivals = self.moves..2 * self.moves;
        let missing = |(event, before): (usize, &Vec<u32>)| {
            before.len() + usize::from(arrivals.contains(&event))
        };
        let events = self.before.len();
        let mut sort = Sort {
            missing: self.before.iter().enumerate().map(missing).collect(),
            passed: vec![0; events],
            done: vec![false; events],
            ready: (0..events).collect(),
            able: VecDeque::new(),
            seen: vec![usize::MAX; events],
            steps: vec![],
            plan: self,
        };
        loop {
            while let Some(event) = sort.ready.pop_front() {
                sort.look_at(event);
            }
            // Every remaining move waits for another one now.
            while sort.able.front().is_some_and(|index| sort.done[*index]) {
                sort.able.pop_front();
            }
            let Some(start) = sort.able.front() else {
                break;
            };
            let index = sort.in_circle(*start, &wait);
            sort.steps.push(Step::Leave(index));
            sort.complete(index);
        }
        self.steps = std::mem::take(&mut sort.steps);
    }
}

/// Which events concern a name.
#[derive(Default)]
struct Names<'a> {
    leaving: HashMap<&'a [u16], u32>,
    arriving: HashMap<&'a [u16], u32>,
    /// Items in the same folder have the same folders above them.
    known: HashMap<&'a [u16], Above>,
}

impl<'a> Names<'a> {
    fn above(&mut self, path: &'a [u16]) -> Above {
        let mut above = Above::default();
        let Some(parent) = folders(path).next() else {
            return above;
        };
        if let Some(known) = self.known.get(parent) {
            return *known;
        }
        for folder in folders(path) {
            if let Some(event) = self.leaving.get(folder) {
                above.leaves.get_or_insert(*event);
                above.leaves_last = Some(*event);
            }
            if let Some(event) = self.arriving.get(folder) {
                above.arrives.get_or_insert(*event);
            }
        }
        self.known.insert(parent, above);
        above
    }
}

struct Sort<'a> {
    plan: &'a Plan,
    /// How many events must still come before each.
    missing: Vec<usize>,
    /// How many of them were found done, so that nobody looks at them again.
    passed: Vec<usize>,
    done: Vec<bool>,
    ready: VecDeque<usize>,
    /// Moves that could leave and not arrive.
    able: VecDeque<usize>,
    seen: Vec<usize>,
    steps: Vec<Step>,
}

impl Sort<'_> {
    fn look_at(&mut self, event: usize) {
        let moves = self.plan.moves;
        if self.done[event] {
            return;
        }
        if event >= 2 * moves {
            if self.missing[event] == 0 {
                let index = event - 2 * moves;
                self.steps.push(match index.checked_sub(self.plan.creates) {
                    Some(index) => Step::Remove(index),
                    None => Step::Create(index),
                });
                self.complete(event);
            }
            return;
        }
        let index = event % moves;
        let (leave, arrive) = (self.plan.leave(index), self.plan.arrive(index));
        if self.done[leave] {
            if self.missing[arrive] == 0 {
                self.steps.push(Step::Arrive(index));
                self.complete(arrive);
            }
        } else if self.missing[leave] == 0 {
            if self.missing[arrive] == 1 {
                self.steps.push(Step::Go(index));
                self.complete(leave);
                self.complete(arrive);
            } else if event == leave {
                self.able.push_back(index);
            }
        }
    }

    fn complete(&mut self, event: usize) {
        self.done[event] = true;
        if event < self.plan.moves {
            let arrive = self.plan.arrive(event);
            self.missing[arrive] -= 1;
            self.ready.push_back(arrive);
        }
        for then in &self.plan.after[event] {
            let then = *then as usize;
            self.missing[then] -= 1;
            self.ready.push_back(then);
        }
    }

    /// One of the events that keep this one from happening.
    fn waits_for(&mut self, event: usize) -> usize {
        let before = &self.plan.before[event];
        let passed = &mut self.passed[event];
        while let Some(first) = before.get(*passed) {
            if !self.done[*first as usize] {
                return *first as usize;
            }
            *passed += 1;
        }
        let moves = self.plan.moves;
        // Nothing keeps an item from leaving except that it cannot arrive.
        if event < moves {
            event + moves
        } else {
            event - moves
        }
    }

    /// Follows the question what a move waits for until it comes round in a circle. Returns a
    /// move of the circle that can leave.
    fn in_circle(&mut self, start: usize, wait: impl Fn(usize) -> bool) -> usize {
        let mut path = vec![];
        let mut event = self.plan.arrive(start);
        while self.seen[event] == usize::MAX {
            self.seen[event] = path.len();
            path.push(event);
            event = self.waits_for(event);
        }
        let circle = &path[self.seen[event]..];
        let can_leave = |event: &&usize| **event < self.plan.moves && self.missing[**event] == 0;
        let mut able = circle.iter().filter(can_leave);
        let index = able.clone().find(|index| wait(**index)).or(able.next());
        let index = index.copied().unwrap_or(start);
        for event in path {
            self.seen[event] = usize::MAX;
        }
        index
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::names::key;
    use std::collections::{HashMap, HashSet};
    use std::path::{MAIN_SEPARATOR_STR, Path};

    fn keys(path: &str) -> Vec<u16> {
        key(path.replace('/', MAIN_SEPARATOR_STR).as_ref())
    }

    fn plan(moves: &[(&str, &str)], creates: &[&str], removes: &[&str]) -> Vec<Step> {
        let moves: Vec<Keys> = moves
            .iter()
            .map(|(from, to)| Keys {
                from: keys(from),
                to: keys(to),
            })
            .collect();
        let all = |paths: &[&str]| paths.iter().map(|path| keys(path)).collect::<Vec<_>>();
        Plan::new(&moves, &all(creates), &all(removes), |_| true).steps
    }

    #[test]
    fn a_name_is_free_before_it_is_taken() {
        use Step::*;
        assert_eq!(
            plan(&[("/a", "/b"), ("/b", "/c")], &[], &[]),
            [Go(1), Go(0)]
        );
        assert_eq!(plan(&[("/a", "/A")], &[], &[]), [Go(0)]);
        let swap = [("/a", "/b"), ("/b", "/a")];
        assert_eq!(plan(&swap, &[], &[]), [Leave(1), Go(0), Arrive(1)]);
        // What only waits for the circle does not need a temporary name.
        let with_tail = [
            ("/x", "/a"),
            ("/a", "/b"),
            ("/b", "/c"),
            ("/c", "/b2"),
            ("/b2", "/b"),
        ];
        let steps = plan(&with_tail, &[], &[]);
        let left = steps.iter().filter(|step| matches!(step, Leave(_)));
        assert_eq!(left.count(), 1, "{steps:?}");
        assert!(
            !steps.contains(&Leave(0)) && !steps.contains(&Leave(1)),
            "{steps:?}"
        );
    }

    #[test]
    fn folders_come_before_their_contents_and_go_after_them() {
        use Step::*;
        assert_eq!(
            plan(&[("/a/x", "/x"), ("/a", "/b")], &[], &[]),
            [Go(0), Go(1)]
        );
        assert_eq!(
            plan(&[("/x", "/b/x"), ("/a", "/b")], &[], &[]),
            [Go(1), Go(0)]
        );
        let into_new = plan(&[("/x", "/n/m/x")], &["/n", "/n/m"], &[]);
        assert_eq!(into_new, [Create(0), Create(1), Go(0)]);
        let out_of = plan(&[("/n/m/x", "/x")], &[], &["/n", "/n/m"]);
        assert_eq!(out_of, [Go(0), Remove(1), Remove(0)]);
        // The new folder takes the name of the old one, and the item stays in it.
        let steps = plan(&[("/a", "/b"), ("/a/x", "/a/x")], &["/a"], &[]);
        assert_eq!(steps, [Leave(1), Go(0), Create(0), Arrive(1)]);
        let steps = plan(&[("/a", "/b")], &["/b/c"], &[]);
        assert_eq!(steps, [Go(0), Create(0)]);
        let steps = plan(&[("/a", "/b"), ("/a/x", "/b/y")], &[], &[]);
        assert_eq!(steps, [Leave(1), Go(0), Arrive(1)]);
    }

    /// Carries out random plans on a pretend disk.
    #[test]
    fn every_order_fulfils_all_rules() {
        let mut random = 1_u64;
        let mut next = |below: u64| {
            random = random
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1);
            (random >> 33) % below
        };
        for round in 0..3000 {
            // A tree of folders, all of whose items may move.
            let mut items: Vec<String> = vec![];
            for number in 0..8 {
                let folder = match next(items.len() as u64 + 1) as usize {
                    0 => "",
                    index => &items[index - 1],
                };
                items.push(format!("{folder}/{number}"));
            }
            // Where each item is in the end: beside or inside another one, under any name.
            let mut finally: HashMap<usize, (Option<usize>, u64)> = HashMap::new();
            let mut names = HashSet::new();
            for index in 0..items.len() {
                let above = (0..index).filter(|_| next(3) == 0).last();
                let mut name = next(8);
                while !names.insert((above, name)) {
                    name += 1;
                }
                finally.insert(index, (above, name));
            }
            let path = |mut index: usize| {
                let mut path = String::new();
                loop {
                    let (above, name) = finally[&index];
                    path = format!("/{name}{path}");
                    match above {
                        Some(above) => index = above,
                        None => return path,
                    }
                }
            };
            let targets: Vec<String> = (0..items.len()).map(path).collect();
            let moves: Vec<(&str, &str)> = items
                .iter()
                .zip(&targets)
                .map(|(from, to)| (&**from, &**to))
                .collect();
            let steps = plan(&moves, &[], &[]);

            let mut disk: HashMap<String, usize> = items.iter().cloned().zip(0..).collect();
            let mut change = |from: &str, to: &str| {
                assert!(disk.contains_key(from), "round {round}: {from} is gone");
                assert!(!disk.contains_key(to), "round {round}: {to} is taken");
                let above = Path::new(to).parent().unwrap().to_str().unwrap();
                assert!(
                    above == "/" || disk.contains_key(above),
                    "round {round}: {above}"
                );
                let inside = format!("{from}/");
                let all: Vec<String> = disk.keys().cloned().collect();
                for path in all {
                    if path == from || path.starts_with(&inside) {
                        let item = disk.remove(&path).unwrap();
                        disk.insert(format!("{to}{}", &path[from.len()..]), item);
                    }
                }
            };
            for step in steps {
                match step {
                    Step::Go(i) if items[i] == targets[i] => {}
                    Step::Go(i) => change(&items[i], &targets[i]),
                    Step::Leave(i) => change(&items[i], &format!("/wait{i}")),
                    Step::Arrive(i) => change(&format!("/wait{i}"), &targets[i]),
                    Step::Create(_) | Step::Remove(_) => unreachable!(),
                }
            }
            for (index, target) in targets.iter().enumerate() {
                assert_eq!(disk.get(target), Some(&index), "round {round}");
            }
        }
    }
}
