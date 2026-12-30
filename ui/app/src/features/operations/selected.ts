// What the commands for files act on: the folder on screen, and what is selected in it.
import type { FileKind, ItemRef, Listing } from "@goodfiles/contracts";
import { call } from "../../core/bridge";
import { activeTab, placeOf, useNavigation } from "../../core/navigation";
import { childPath } from "../folder/path";
import type { Selection } from "../folder/selection";
import { useFolder } from "../folder/store";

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

/** Where they are on the disk, in the order of the list. Those without a path are left out. */
export async function selectedPaths(): Promise<string[]> {
  if (!openedFolder()?.isVirtual) return selectedEntries().map(({ path }) => path);
  const { paths } = await call("browse.itemPaths", { items: selectedRefs() });
  return paths.filter((path) => path !== "");
}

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

/** Whether something in the folder on screen has this name. Windows ignores the letter case. */
export function isTaken(name: string): boolean {
  const { listing } = useFolder.getState();
  if (!listing) return false;
  // As it is written first, which is quick.
  if (listing.find(new Set([name])).length > 0) return true;
  const wanted = name.toLowerCase();
  for (const each of listing.names(listing.ids())) if (each.toLowerCase() === wanted) return true;
  return false;
}
