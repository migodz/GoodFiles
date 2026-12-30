// Gives an item of the list on screen another name, in the place of its name.
import type { ItemRef, Operation } from "@goodfiles/contracts";
import { create } from "zustand";
import { call, HostError } from "../../../core/bridge";
import { notify, showError } from "../../../core/notice";
import { childPath } from "../../folder/path";
import { revealCurrent, select, useFolder } from "../../folder/store";
import { type Moment, moment } from "../attention";
import { nameReason } from "../name-reason";
import type { NameProblem } from "../names";
import { nameProblem } from "../names";
import { parentPath } from "../paths";
import { attempt, selectCreated, tell } from "../perform";
import { canWrite, isTaken, type OpenFolder, openedFolder } from "../selected";

export interface Naming {
  /** Of the list. */
  listing: number;
  /** Its path, for when the folder is left before the name is confirmed. */
  path: Promise<string | undefined>;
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
export function problemOf({ listing, name, before }: Naming): NamingProblem | null {
  if (name === before) return null;
  const problem = nameProblem(name);
  if (problem) return problem;
  // After another folder has opened, only the host can tell what is in the one before.
  if (useFolder.getState().listing?.id !== listing) return null;
  const isOther = name.toLowerCase() !== before.toLowerCase();
  return isOther && isTaken(name) ? "taken" : null;
}

/** For the item with this number, or for the only one that is selected. */
export function startRename(entry?: number): void {
  const { naming, waiting } = getState();
  const { listing, selection } = useFolder.getState();
  const folder = openedFolder();
  if (!listing || !folder || !canWrite()) return;
  const [only] = selection.in(listing.ids());
  const id = entry ?? only;
  const found = id === undefined ? null : listing.entry(id);
  if (id === undefined || !found) return;
  if (naming?.listing === listing.id && naming.entry === id) return;
  // What is being typed for another one is not lost.
  leaveNaming();
  if (order?.listing !== listing.id || !naming) {
    order = { listing: listing.id, ids: listing.ids().slice() };
  }
  select(listing.rowOf(id));
  revealCurrent();
  const { kind } = found;
  // The list can still have the name before.
  const name = waiting.get(id)?.name ?? found.name;
  const isFolder = kind === "folder";
  const path = pathOf({ kind: "entry", listing: listing.id, entry: id }, folder, name);
  setState({ naming: { listing: listing.id, path, entry: id, isFolder, before: name, name } });
}

async function pathOf(
  item: ItemRef,
  folder: OpenFolder,
  name: string,
): Promise<string | undefined> {
  if (!folder.isVirtual) return childPath(folder.path, name);
  const answer = await call("browse.itemPaths", { items: [item] }).catch(() => null);
  return answer?.paths[0] || undefined;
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
export function leaveNaming(): void {
  const { naming } = getState();
  if (!naming || confirmNaming()) return;
  const problem = problemOf(naming);
  giveUpNaming();
  if (problem) {
    const reason = nameReason(problem, naming.name);
    notify({ kind: "error", text: "operations.notRenamed", values: { reason } });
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
async function refOf(
  { listing, entry }: Naming,
  path: Promise<string | undefined>,
): Promise<ItemRef> {
  if (useFolder.getState().opened?.listing === listing) return { kind: "entry", listing, entry };
  const known = await path;
  if (known === undefined) throw new HostError({ code: "notFound" });
  return { kind: "path", path: known };
}

/** The new names that are being given, the last one of each item, and its path afterwards. */
const giving = new Map<string, Promise<string | undefined>>();

/** One after another: the second name is given to an item that has the first one already. */
async function rename(naming: Naming): Promise<void> {
  const key = `${naming.listing} ${naming.entry}`;
  const since = moment();
  // Not when a click on another item has confirmed the name.
  const isSelected = useFolder.getState().selection.has(naming.entry);
  const before = giving.get(key);
  const own = (before ?? Promise.resolve(undefined))
    .catch(() => undefined)
    // After a first name that was not given, it is still where it was before that.
    .then((path) => carryOut(naming, before ? path : naming.path, since, isSelected))
    .finally(() => {
      if (giving.get(key) === own) giving.delete(key);
    });
  giving.set(key, own);
  setState(({ waiting }) => ({ waiting: new Map(waiting).set(naming.entry, naming) }));
  await own;
}

/** The answer is the path of the item, whether it has the new name or not. */
async function carryOut(
  naming: Naming,
  at: Promise<string | undefined> | string | undefined,
  since: Moment,
  isSelected: boolean,
): Promise<string | undefined> {
  const { entry, name } = naming;
  const path = Promise.resolve(at);
  const forget = () =>
    setState(({ waiting }) => {
      if (waiting.get(entry) !== naming) return {};
      const rest = new Map(waiting);
      rest.delete(entry);
      return { waiting: rest };
    });
  try {
    const operation: Operation = {
      kind: "rename",
      changes: [{ item: await refOf(naming, path), newName: name }],
    };
    const outcome = await attempt(operation, { since, onDenied: forget });
    tell(operation, outcome);
    if (isSelected) selectCreated(outcome);
    const known = await path;
    if (outcome.status.state !== "done") return known;
    await isListed(naming);
    return known && childPath(parentPath(known), name);
  } finally {
    forget();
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
