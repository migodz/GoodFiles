// What the commands for files act on: the folder on screen, and what is selected in it.
import type { FileKind, ItemRef, Listing } from "@goodfiles/contracts";
import { call } from "../../core/bridge";
import { activeTab, placeOf, useNavigation } from "../../core/navigation";
import { childPath } from "../folder/path";
import type { Selection } from "../folder/selection";
import { useFolder } from "../folder/store";
import { paced } from "./pace";

/** Stores that everything below reads, for the `watch` of a command. */
export const watch = [useFolder, useNavigation] as const;

export interface OpenFolder {
  path: string;
  canWrite: boolean;
  hasRecycleBin: boolean;
  isNetwork: boolean;
  /** Names in it do not lead to the items: only the host knows their paths. */
  isVirtual: boolean;
}

/** `null` on a page without a folder, and until the folder is open. */
export function openedFolder(): OpenFolder | null {
  const { opened } = useFolder.getState();
  if (!opened || placeOf(activeTab()).kind !== "folder") return null;
  const { canWrite, hasRecycleBin, isNetwork, isVirtual = false } = opened.capabilities;
  return { path: opened.path, canWrite, hasRecycleBin, isNetwork, isVirtual };
}

export const canWrite = (): boolean => openedFolder()?.canWrite === true;
export const countSelected = (): number =>
  openedFolder() ? useFolder.getState().selection.size : 0;

/** Entry numbers in the order of the list. */
function selectedIds(): Uint32Array {
  const { listing, selection } = useFolder.getState();
  return listing && countSelected() > 0 ? selection.in(listing.ids()) : new Uint32Array();
}

/** In the order of the list. Meant for the moment in which a command starts. */
export function selectedRefs(): ItemRef[] {
  const { opened } = useFolder.getState();
  if (!opened) return [];
  return Array.from(selectedIds(), (entry) => ({ kind: "entry", listing: opened.listing, entry }));
}

type Entry = NonNullable<ReturnType<Listing["entry"]>>;

export interface SelectedEntry extends Entry {
  path: string;
}

/** At most so many, in the order of the list. */
export function selectedEntries(most = Number.POSITIVE_INFINITY): SelectedEntry[] {
  const { listing, opened } = useFolder.getState();
  if (!listing || !opened) return [];
  return Array.from(selectedIds().subarray(0, most), (id) => listing.entry(id))
    .filter((entry) => entry !== null)
    .map((entry) => ({ ...entry, path: childPath(opened.path, entry.name) }));
}

export interface SelectedItem extends SelectedEntry {
  item: ItemRef;
}

/** With their places on the disk, in the order of the list. Those without a path are left out. */
export async function selectedItems(
  most = Number.POSITIVE_INFINITY,
): Promise<readonly SelectedItem[]> {
  const isVirtual = openedFolder()?.isVirtual === true;
  const { listing, opened } = useFolder.getState();
  if (!listing || !opened) return [];
  const chosen: SelectedItem[] = [];
  const pace = paced();
  // A copy, because the order of the list can change meanwhile.
  for (const [i, id] of selectedIds().slice(0, most).entries()) {
    if (i % 100 === 99) await pace();
    const entry = listing.entry(id);
    const item: ItemRef = { kind: "entry", listing: opened.listing, entry: id };
    if (entry) chosen.push({ ...entry, path: childPath(opened.path, entry.name), item });
  }
  if (!isVirtual || chosen.length === 0) return chosen;
  const { paths } = await call("browse.itemPaths", { items: chosen.map(({ item }) => item) });
  return chosen
    .map((each, i) => ({ ...each, path: paths[i] ?? "" }))
    .filter(({ path }) => path !== "");
}

export const selectedPaths = async (): Promise<string[]> =>
  (await selectedItems()).map(({ path }) => path);

/** Of the files alone, without what is in folders. */
export function selectedBytes(): number {
  return useFolder.getState().listing?.bytes(selectedIds()) ?? 0;
}

/** Those of these paths that the folder on screen shows. */
export function entriesNamed(paths: readonly string[]): SelectedEntry[] {
  const { listing, opened } = useFolder.getState();
  if (!listing || !opened) return [];
  const wanted = new Set(paths);
  const names = new Set(paths.map((path) => path.slice(path.lastIndexOf("\\") + 1)));
  return Array.from(listing.find(names), (id) => listing.entry(id))
    .filter((entry) => entry !== null)
    .map((entry) => ({ ...entry, path: childPath(opened.path, entry.name) }))
    .filter(({ path }) => wanted.has(path));
}

/** Asked by every command of a menu, and there can be 100,000 items. */
let known: { selection: Selection; revision: number; kinds: ReadonlySet<FileKind> } | null = null;

/** The kinds among what is selected. */
export function selectedKinds(): ReadonlySet<FileKind> {
  const { listing, selection } = useFolder.getState();
  if (!listing || countSelected() === 0) return NO_KINDS;
  if (known?.selection === selection && known.revision === listing.revision) return known.kinds;
  const kinds = listing.kinds(selectedIds());
  known = { selection, revision: listing.revision, kinds };
  return kinds;
}

const NO_KINDS: ReadonlySet<FileKind> = new Set();

/**
 * Whether something in the folder on screen has this name. Windows ignores the letter case. What
 * a library shows lies in several folders, so that only the host knows it there.
 */
export const isTaken = (name: string): boolean =>
  !openedFolder()?.isVirtual && useFolder.getState().listing?.has(name) === true;

/** Whether everything that is selected is of these kinds. */
export const areOnly = (...kinds: FileKind[]) => {
  const found = selectedKinds();
  return found.size > 0 && [...found].every((kind) => kinds.includes(kind));
};
export const isSingle = (...kinds: FileKind[]) => countSelected() === 1 && areOnly(...kinds);
