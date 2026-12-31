// Gives an item of the list on screen another name, in the place of its name.
import type { ItemRef } from "@goodfiles/contracts";
import { create } from "zustand";
import { call } from "../../../core/bridge";
import { notify, showError } from "../../../core/notice";
import { childPath } from "../../folder/path";
import { revealCurrent, select, useFolder } from "../../folder/store";
import { moment } from "../attention";
import { nameReason } from "../name-reason";
import type { NameProblem } from "../names";
import { nameProblem } from "../names";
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
  if (naming.name === naming.before) return true;
  const since = moment();
  // Not when a click on another item has confirmed the name.
  const isSelected = useFolder.getState().selection.has(naming.entry);
  setState(({ waiting }) => ({ waiting: new Map(waiting).set(naming.entry, naming) }));
  import("./rename")
    .then(({ rename }) => rename(naming, since, isSelected))
    .catch((error: unknown) => {
      forgetName(naming);
      showError(error);
    });
  return true;
}

/** The list has it, or it was not given. */
export function forgetName(naming: Naming): void {
  setState(({ waiting }) => {
    if (waiting.get(naming.entry) !== naming) return {};
    const rest = new Map(waiting);
    rest.delete(naming.entry);
    return { waiting: rest };
  });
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
