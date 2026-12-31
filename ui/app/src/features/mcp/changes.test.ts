import type { ChangeKind, ErrorInfo, ProposedChange } from "@goodfiles/contracts";
import { expect, test } from "vitest";
import { reviewOf } from "./changes";

const change = (id: number, path: string, kind: ChangeKind, problem?: ErrorInfo) =>
  ({
    id,
    path,
    change: kind,
    kind: kind.kind === "createFolder" ? "folder" : "document",
    size: null,
    takenMs: null,
    modifiedMs: null,
    label: null,
    reason: null,
    renumbered: null,
    problem: problem ?? null,
  }) satisfies ProposedChange;
const create = (id: number, path: string, problem?: ErrorInfo) =>
  change(id, path, { kind: "createFolder" }, problem);
const move = (id: number, path: string, target: string, problem?: ErrorInfo) =>
  change(id, path, { kind: "move", target }, problem);
const rename = (id: number, path: string, newName: string, problem?: ErrorInfo) =>
  change(id, path, { kind: "rename", newName }, problem);
const inUse: ErrorInfo = { code: "inUse" };

const ids = (changes: readonly ProposedChange[]) => changes.map(({ id }) => id);

test("moves are listed by where they go, and every change is in the list once", () => {
  const plan = [
    create(1, "D:\\B"),
    create(2, "D:\\Empty"),
    move(3, "C:\\x.pdf", "D:\\B"),
    move(4, "C:\\y.pdf", "D:\\A"),
    move(5, "C:\\z.pdf", "d:\\b\\"),
    rename(6, "C:\\old.txt", "new.txt"),
  ];
  const { groups, folders, renames } = reviewOf(plan);
  expect(groups.map(({ target, created, items }) => [target, created?.id, ids(items)])).toEqual([
    ["D:\\B", 1, [3, 5]],
    ["D:\\A", undefined, [4]],
  ]);
  expect(ids(folders)).toEqual([2]);
  expect(ids(renames)).toEqual([6]);
});

test("everything is chosen at first, except for what cannot be done", () => {
  const review = reviewOf([
    move(1, "C:\\a", "D:\\A"),
    move(2, "C:\\b", "D:\\A", inUse),
    create(3, "D:\\C"),
    create(4, "D:\\D", inUse),
    rename(5, "C:\\c", "d"),
    rename(6, "C:\\e", "f", inUse),
  ]);
  expect([...review.all]).toEqual([1, 3, 5]);
  expect(review.accepted(review.all)).toEqual([1, 3, 5]);
  expect(review.can(2)).toBe(false);
  // Not even when it is asked for.
  expect([...review.choose(new Set(), [2, 4, 6], true)]).toEqual([]);
  expect(review.accepted(new Set([1, 2, 4, 6]))).toEqual([1]);
});

test("a new folder comes with the first item that goes there, and leaves with the last", () => {
  const review = reviewOf([
    create(1, "D:\\New"),
    move(2, "C:\\a", "D:\\New"),
    move(3, "C:\\b", "D:\\New"),
    move(4, "C:\\c", "D:\\Old"),
  ]);
  expect(review.accepted(review.all)).toEqual([1, 2, 3, 4]);
  // It is not counted: what the user counts are the items.
  expect(review.all.size).toBe(3);
  const one = review.choose(review.all, [2], false);
  expect(review.accepted(one)).toEqual([1, 3, 4]);
  const none = review.choose(one, [3], false);
  expect(review.accepted(none)).toEqual([4]);
  expect(review.accepted(review.choose(none, [2], true))).toEqual([1, 2, 4]);
});

test("a folder within a new folder needs the one around it", () => {
  // The host makes all missing parts of the path.
  const review = reviewOf([
    create(1, "D:\\a"),
    create(2, "D:\\a\\b"),
    create(3, "D:\\a\\b\\c"),
    move(4, "C:\\x", "D:\\a\\b\\c"),
    move(5, "C:\\y", "D:\\a\\b\\c"),
  ]);
  expect(ids(review.folders)).toEqual([1, 2]);
  expect(review.accepted(review.all)).toEqual([1, 2, 3, 4, 5]);
  // The folders were only there for the items.
  const without = review.choose(review.all, [4, 5], false);
  expect([...without]).toEqual([]);
  expect(review.accepted(without)).toEqual([]);
  // One item brings all of them back.
  const again = review.choose(without, [5], true);
  expect([...again].toSorted()).toEqual([1, 2, 5]);
  expect(review.accepted(again)).toEqual([1, 2, 3, 5]);
  // Without the outer folder nothing can go into it.
  expect([...review.choose(review.all, [1], false)]).toEqual([]);
  expect([...review.choose(review.all, [2], false)]).toEqual([]);
  // They can still be made alone.
  expect(review.accepted(review.choose(without, [2], true))).toEqual([1, 2]);
});

test("new folders without items are chosen one by one, each with the one around it", () => {
  const review = reviewOf([create(1, "D:\\a"), create(2, "D:\\a\\b"), create(3, "D:\\ab")]);
  expect(ids(review.folders)).toEqual([1, 2, 3]);
  expect(review.accepted(review.choose(review.all, [2], false))).toEqual([1, 3]);
  expect(review.accepted(review.choose(review.all, [1], false))).toEqual([3]);
  expect(review.accepted(review.choose(new Set(), [2], true))).toEqual([1, 2]);
});

test("nothing goes into a folder that cannot be made", () => {
  const review = reviewOf([
    create(1, "D:\\a", inUse),
    create(2, "D:\\a\\b"),
    move(3, "C:\\x", "D:\\a\\b"),
    move(4, "C:\\y", "D:\\Old"),
  ]);
  expect([...review.all]).toEqual([4]);
  expect([1, 2, 3, 4].map(review.can)).toEqual([false, false, false, true]);
  expect(review.problem(3)).toEqual(inUse);
  expect(review.accepted(new Set([3, 4]))).toEqual([4]);
});

test("a folder that is named twice is shown twice, and made for the items once", () => {
  const review = reviewOf([create(1, "D:\\a"), create(2, "D:\\A"), move(3, "C:\\x", "D:\\a")]);
  expect(ids(review.folders)).toEqual([2]);
  expect(review.accepted(review.choose(review.all, [2], false))).toEqual([1, 3]);
});

test("a group is partly chosen when any of its items is not", () => {
  const review = reviewOf([
    move(1, "C:\\a", "D:\\A"),
    move(2, "C:\\b", "D:\\A"),
    move(3, "C:\\c", "D:\\B"),
    move(4, "C:\\d", "D:\\B", inUse),
    move(5, "C:\\e", "D:\\C", inUse),
  ]);
  const states = (chosen: ReadonlySet<number>) =>
    review.groups.map((group) => review.stateOf(group, chosen));
  expect(states(review.all)).toEqual(["all", "some", "never"]);
  expect(states(review.choose(review.all, [2], false))).toEqual(["some", "some", "never"]);
  expect(states(new Set())).toEqual(["none", "none", "never"]);
});

test("a press on a group chooses all that is left of it, and then nothing", () => {
  const review = reviewOf([
    move(1, "C:\\a", "D:\\A"),
    move(2, "C:\\b", "D:\\A"),
    move(3, "C:\\c", "D:\\A", inUse),
  ]);
  const [group] = review.groups;
  if (!group) throw new Error("no group");
  const none = review.toggleGroup(group, review.all);
  expect([...none]).toEqual([]);
  expect([...review.toggleGroup(group, new Set([2]))].toSorted()).toEqual([1, 2]);
});

/** What the host checks before it does anything, see `Proposal::accepts` in crates/mcp. */
function hostTakes(plan: readonly ProposedChange[], accepted: readonly number[]): boolean {
  const chosen = new Set(accepted);
  const folders = plan.filter(({ change: { kind } }) => kind === "createFolder");
  const made = folders.filter(({ id }) => chosen.has(id));
  const moves = plan.some(({ id, change: { kind } }) => chosen.has(id) && kind !== "createFolder");
  return (
    accepted.length > 0 &&
    chosen.size === accepted.length &&
    folders.slice(0, made.length).every(({ id }) => chosen.has(id)) &&
    (made.length === folders.length || !moves)
  );
}

test("whatever is pressed, what is sent is what is ticked, and the host can do it", () => {
  // Numbers that look random, but are the same every time.
  let seed = 7;
  const next = (below: number) => {
    seed = (seed * 48271) % 2147483647;
    return seed % below;
  };
  for (let round = 0; round < 200; round += 1) {
    const depth = next(4);
    const items = next(5) + (depth === 0 ? 1 : 0);
    let target = "D:\\Base";
    const plan: ProposedChange[] = [];
    for (let at = 0; at < depth; at += 1) {
      target += `\\${at}`;
      plan.push(create(plan.length + 1, target));
    }
    for (let at = 0; at < items; at += 1) {
      const problem = next(6) === 0 ? inUse : undefined;
      plan.push(move(plan.length + 1, `C:\\${at}`, target, problem));
    }
    const review = reviewOf(plan);
    let chosen: ReadonlySet<number> = review.all;
    for (let press = 0; press < 12; press += 1) {
      const accepted = review.accepted(chosen);
      // Every tick is sent. What is added are folders that the ticked items go to.
      for (const id of chosen) expect(accepted).toContain(id);
      const added = accepted.filter((id) => !chosen.has(id));
      const shown = review.groups.filter((group) => group.items.some(({ id }) => chosen.has(id)));
      expect(added).toEqual(shown.flatMap(({ created }) => (created ? [created.id] : [])));
      if (chosen.size > 0) expect(hostTakes(plan, accepted)).toBe(true);
      else expect(accepted).toEqual([]);
      const one = plan[next(plan.length)];
      if (one) chosen = review.choose(chosen, [one.id], !chosen.has(one.id));
    }
  }
});
