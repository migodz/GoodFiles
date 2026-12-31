// What an application wants to change, as the user reviews it, and what becomes of their choice.
// Nothing may be done that was not on screen with a tick, so all of it is decided here.
import type { ErrorInfo, ProposedChange } from "@goodfiles/contracts";
import { isSame, isWithin } from "../settings/paths";

/** Items that go to the same folder. */
export interface Group {
  target: string;
  /** Set when the folder has to be made first. That is done as soon as one item goes there. */
  created: ProposedChange | null;
  items: readonly ProposedChange[];
}

/** Changes with a tick, by `ProposedChange.id`. The new folders of groups are never in it. */
export type Chosen = ReadonlySet<number>;

export interface Review {
  groups: readonly Group[];
  /** New folders that no item goes to directly. They have a tick of their own. */
  folders: readonly ProposedChange[];
  renames: readonly ProposedChange[];
  /** All that can be done: what is chosen at first. */
  all: Chosen;
  can: (id: number) => boolean;
  /** Why it cannot be done. */
  problem: (id: number) => ErrorInfo | null;
  choose: (chosen: Chosen, ids: readonly number[], on: boolean) => Chosen;
  toggleGroup: (group: Group, chosen: Chosen) => Chosen;
  /** `never` when none of its items can be moved. */
  stateOf: (group: Group, chosen: Chosen) => "all" | "some" | "none" | "never";
  /** For `McpDecision.Apply`: what has a tick, and the new folders that this needs. */
  accepted: (chosen: Chosen) => number[];
}

const isFolder = ({ change }: ProposedChange) => change.kind === "createFolder";

function groupsOf(changes: readonly ProposedChange[]): Group[] {
  const groups: { target: string; created: ProposedChange | null; items: ProposedChange[] }[] = [];
  for (const item of changes) {
    if (item.change.kind !== "move") continue;
    const { target } = item.change;
    const group = groups.find((each) => isSame(each.target, target));
    if (group) group.items.push(item);
    else {
      const made = changes.find((each) => isFolder(each) && isSame(each.path, target));
      groups.push({ target, created: made ?? null, items: [item] });
    }
  }
  return groups;
}

export function reviewOf(changes: readonly ProposedChange[]): Review {
  const groups = groupsOf(changes);
  const ofGroups = new Set(groups.flatMap(({ created }) => (created ? [created.id] : [])));
  const folders = changes.filter((change) => isFolder(change) && !ofGroups.has(change.id));
  const renames = changes.filter(({ change }) => change.kind === "rename");

  const made = changes.filter(isFolder);
  /** New folders that must be there before the change can be made. */
  const needs = new Map<number, readonly ProposedChange[]>();
  for (const each of changes) {
    const { change, path } = each;
    const place = change.kind === "move" ? change.target : path;
    needs.set(
      each.id,
      made.filter((other) => {
        if (other === each || !isWithin(place, other.path)) return false;
        // One that is named twice does not wait for itself.
        return !isSame(place, other.path) || (change.kind === "move" && ofGroups.has(other.id));
      }),
    );
  }
  const needsOf = (id: number) => needs.get(id) ?? [];
  const byId = new Map(changes.map((change) => [change.id, change]));
  const problem = (id: number): ErrorInfo | null =>
    byId.get(id)?.problem ?? needsOf(id).find((folder) => folder.problem)?.problem ?? null;
  const can = (id: number) => byId.has(id) && problem(id) === null;

  const own = changes.filter(({ id }) => !ofGroups.has(id));
  const all: Chosen = new Set(own.map(({ id }) => id).filter(can));
  /** Folders that are only made because items go somewhere inside. */
  const forItems = folders.filter((folder) =>
    changes.some(({ id, change }) => change.kind === "move" && needsOf(id).includes(folder)),
  );

  const choose: Review["choose"] = (chosen, ids, on) => {
    const next = new Set(chosen);
    const isNeeded = (folder: ProposedChange) =>
      [...next].some((id) => needsOf(id).includes(folder));
    if (on) {
      for (const id of ids) {
        if (!all.has(id)) continue;
        next.add(id);
        for (const folder of needsOf(id)) if (all.has(folder.id)) next.add(folder.id);
      }
      return next;
    }
    const before = forItems.filter(isNeeded);
    for (const id of ids) {
      next.delete(id);
      for (const other of chosen) {
        if (needsOf(other).some((folder) => folder.id === id)) next.delete(other);
      }
    }
    // From the innermost one, because it needs those around it.
    for (const folder of before.toReversed()) if (!isNeeded(folder)) next.delete(folder.id);
    return next;
  };
  const possible = ({ items }: Group) => items.map(({ id }) => id).filter(can);

  return {
    groups,
    folders,
    renames,
    all,
    can,
    problem,
    choose,
    toggleGroup: (group, chosen) => {
      const ids = possible(group);
      return choose(chosen, ids, !ids.every((id) => chosen.has(id)));
    },
    stateOf: (group, chosen) => {
      if (possible(group).length === 0) return "never";
      const count = group.items.filter(({ id }) => chosen.has(id)).length;
      return count === 0 ? "none" : count === group.items.length ? "all" : "some";
    },
    accepted: (chosen) => {
      const ids = new Set([...chosen].filter((id) => all.has(id)));
      for (const id of [...ids]) for (const folder of needsOf(id)) ids.add(folder.id);
      return changes.map(({ id }) => id).filter((id) => ids.has(id));
    },
  };
}
