// What the commands for files act on: the folder on screen, and what is selected in it.
import type { FileKind, ItemRef, Listing } from "@goodfiles/contracts";
import { call } from "../../core/bridge";
import { activeTab, type Place, placeOf, useNavigation } from "../../core/navigation";
import { childPath } from "../folder/path";
import { Selection } from "../folder/selection";
import { isOnScreen, useFolder } from "../folder/store";
import { type Moment, moment } from "./attention";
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

/**
 * What a command works on, taken in the moment in which it starts. All of it can change while the
 * command waits for something, so nothing after that may look for itself.
 */
export interface Chosen {
  place: Place;
  /** `null` on a page without a folder, and until the folder is open. */
  folder: OpenFolder | null;
  listing: Listing | null;
  /** Empty without a folder. */
  selection: Selection;
  since: Moment;
}

export function chosen(): Chosen {
  const place = placeOf(activeTab());
  const folder = openedFolder();
  const { listing, selection } = useFolder.getState();
  return {
    place,
    folder,
    listing: folder && listing,
    selection: folder ? selection : Selection.none,
    since: moment(),
  };
}

/**
 * `null` on a page without a folder, and until the folder is open: the one before stays on screen
 * for a moment, but nobody means it any more.
 */
export function openedFolder(): OpenFolder | null {
  const { opened } = useFolder.getState();
  if (!opened || !isOnScreen(placeOf(activeTab()))) return null;
  const { canWrite, hasRecycleBin, isNetwork, isVirtual = false } = opened.capabilities;
  return { path: opened.path, canWrite, hasRecycleBin, isNetwork, isVirtual };
}

export const canWrite = (): boolean => openedFolder()?.canWrite === true;
export const countSelected = (): number =>
  openedFolder() ? useFolder.getState().selection.size : 0;

/** Entry numbers in the order of the list. */
const selectedIds = ({ listing, selection }: Chosen): Uint32Array =>
  listing && selection.size > 0 ? selection.in(listing.ids()) : new Uint32Array();

/** In the order of the list. */
export function selectedRefs(of = chosen()): ItemRef[] {
  const { listing } = of;
  if (!listing) return [];
  return Array.from(selectedIds(of), (entry) => ({ kind: "entry", listing: listing.id, entry }));
}

type Entry = NonNullable<ReturnType<Listing["entry"]>>;

export interface SelectedEntry extends Entry {
  path: string;
}

/** At most so many, in the order of the list. */
export function selectedEntries(of = chosen(), most = Number.POSITIVE_INFINITY): SelectedEntry[] {
  const { listing, folder } = of;
  if (!listing || !folder) return [];
  return Array.from(selectedIds(of).subarray(0, most), (id) => listing.entry(id))
    .filter((entry) => entry !== null)
    .map((entry) => ({ ...entry, path: childPath(folder.path, entry.name) }));
}

export interface SelectedItem extends SelectedEntry {
  item: ItemRef;
}

/** With their places on the disk, in the order of the list. Those without a path are left out. */
export async function selectedItems(
  of = chosen(),
  most = Number.POSITIVE_INFINITY,
): Promise<readonly SelectedItem[]> {
  const { listing, folder } = of;
  if (!listing || !folder) return [];
  const found: SelectedItem[] = [];
  const pace = paced();
  // A copy, because the order of the list can change meanwhile.
  for (const [i, id] of selectedIds(of).slice(0, most).entries()) {
    if (i % 100 === 99) await pace();
    const entry = listing.entry(id);
    const item: ItemRef = { kind: "entry", listing: listing.id, entry: id };
    if (entry) found.push({ ...entry, path: childPath(folder.path, entry.name), item });
  }
  if (!folder.isVirtual || found.length === 0) return found;
  const { paths } = await call("browse.itemPaths", { items: found.map(({ item }) => item) });
  return found
    .map((each, i) => ({ ...each, path: paths[i] ?? "" }))
    .filter(({ path }) => path !== "");
}

export const selectedPaths = async (of = chosen()): Promise<string[]> =>
  (await selectedItems(of)).map(({ path }) => path);

/** Of the files alone, without what is in folders. */
export const selectedBytes = (of = chosen()): number => of.listing?.bytes(selectedIds(of)) ?? 0;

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
export function selectedKinds(of = chosen()): ReadonlySet<FileKind> {
  const { listing, selection } = of;
  if (!listing || selection.size === 0) return NO_KINDS;
  if (known?.selection === selection && known.revision === listing.revision) return known.kinds;
  const kinds = listing.kinds(selectedIds(of));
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
