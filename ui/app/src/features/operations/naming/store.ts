// Gives an item of the list on screen another name, in the place of its name.
import type { ItemRef, Operation } from "@goodfiles/contracts";
import { create } from "zustand";
import { showError, showNotice } from "../../../core/notice";
import { childPath } from "../../folder/path";
import { revealCurrent, select, useFolder } from "../../folder/store";
import type { NameProblem } from "../names";
import { nameProblem } from "../names";
import { attempt, selectCreated, tell } from "../perform";
import { canWrite, isTaken, openedFolder } from "../selected";

export interface Naming {
  /** Of the list. */
  listing: number;
  /** Path of the folder. It can be left before the name is confirmed. */
  folder: string;
  /** Number of the item in it. */
  entry: number;
  isFolder: boolean;
  before: string;
  name: string;
}

interface Names {
  /** Being typed. */
  naming: Naming | null;
  /** Already said to the host. They are shown until the list has them. */
  waiting: ReadonlyMap<number, Naming>;
}

export const useNaming = create<Names>(() => ({ naming: null, waiting: new Map() }));
const { getState, setState } = useNaming;

/** The items as they stood when the first name was typed: Tab goes through them in this order. */
let order: { listing: number; ids: Uint32Array } | null = null;

/** The list can take a moment to show a new name after the operation has ended. */
const PATIENCE_MS = 2000;

export type NamingProblem = NameProblem | "taken";

/** Why the name cannot be used; `null` also for the one it has. */
export function problemOf({ name, before }: Naming): NamingProblem | null {
  if (name === before) return null;
  const problem = nameProblem(name);
  if (problem) return problem;
  const isOther = name.toLowerCase() !== before.toLowerCase();
  return isOther && isTaken(name) ? "taken" : null;
}

/** For the item with this number, or for the only one that is selected. */
export function startRename(entry?: number): void {
  const { listing, selection } = useFolder.getState();
  const folder = openedFolder()?.path;
  if (!listing || folder === undefined || !canWrite()) return;
  const [only] = selection.in(listing.ids());
  const id = entry ?? only;
  const found = id === undefined ? null : listing.entry(id);
  if (id === undefined || !found) return;
  if (order?.listing !== listing.id || !getState().naming) {
    order = { listing: listing.id, ids: listing.ids().slice() };
  }
  select(listing.rowOf(id));
  revealCurrent();
  const { name, kind } = found;
  const isFolder = kind === "folder";
  setState({ naming: { listing: listing.id, folder, entry: id, isFolder, before: name, name } });
}

export const typeName = (name: string): void =>
  setState(({ naming }) => (naming ? { naming: { ...naming, name } } : {}));

/** Everything stays as it was. */
export const giveUpNaming = (): void => setState({ naming: null });

/** False while the name cannot be used. */
export function confirmNaming(): boolean {
  const { naming } = getState();
  if (!naming) return true;
  if (problemOf(naming)) return false;
  setState({ naming: null });
  if (naming.name !== naming.before) void rename(naming).catch(showError);
  return true;
}

/** The keyboard went elsewhere, which confirms the name as well. One that is wrong is told. */
export function leaveNaming(textOf: (problem: NamingProblem, name: string) => string): void {
  const { naming } = getState();
  if (!naming || confirmNaming()) return;
  const problem = problemOf(naming);
  giveUpNaming();
  if (problem) {
    const detail = textOf(problem, naming.name);
    showNotice({ kind: "error", text: "operations.notRenamed", values: { reason: detail } });
  }
}

/** Confirms the name, and goes on to the next item or back with -1. */
export function nameNext(by: number): void {
  const { naming } = getState();
  const { listing } = useFolder.getState();
  if (!naming || !listing || !confirmNaming() || order?.listing !== listing.id) return;
  const { ids } = order;
  for (let at = ids.indexOf(naming.entry) + by; at >= 0 && at < ids.length; at += by) {
    const id = ids[at] as number;
    // Others can be gone by now.
    if (!listing.entry(id)) continue;
    // The order stays the one from the beginning.
    const kept = order;
    startRename(id);
    order = kept;
    return;
  }
}

/** By its path when the list that it was in is closed. */
function refOf({ listing, folder, entry, before }: Naming): ItemRef {
  return useFolder.getState().opened?.listing === listing
    ? { kind: "entry", listing, entry }
    : { kind: "path", path: childPath(folder, before) };
}

async function rename(naming: Naming): Promise<void> {
  const { entry, name } = naming;
  const operation: Operation = {
    kind: "rename",
    changes: [{ item: refOf(naming), newName: name }],
  };
  // Not when a click on another item has confirmed the name.
  const isSelected = useFolder.getState().selection.has(entry);
  setState(({ waiting }) => ({ waiting: new Map(waiting).set(entry, naming) }));
  try {
    const outcome = await attempt(operation);
    tell(operation, outcome);
    if (isSelected) selectCreated(outcome);
    if (outcome.status.state === "done") await isListed(naming);
  } finally {
    setState(({ waiting }) => {
      if (waiting.get(entry) !== naming) return {};
      const rest = new Map(waiting);
      rest.delete(entry);
      return { waiting: rest };
    });
  }
}

/** Once the list has the new name, or is another one. */
function isListed({ listing: id, entry, name }: Naming): Promise<void> {
  return new Promise((resolve) => {
    const look = () => {
      const { listing } = useFolder.getState();
      const found = listing?.id === id ? listing.entry(entry) : null;
      if (found && found.name !== name) return;
      stop();
      clearTimeout(timer);
      resolve();
    };
    const stop = useFolder.subscribe(look);
    const timer = setTimeout(() => {
      stop();
      resolve();
    }, PATIENCE_MS);
    look();
  });
}
