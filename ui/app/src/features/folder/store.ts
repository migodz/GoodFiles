// The folder on screen. Rows are read from `listing` while drawing, without waiting.
import type { ErrorInfo, Frame, ListingOpened, SortKey, ViewSpec } from "@goodfiles/contracts";
import { Listing } from "@goodfiles/contracts";
import type { Reveal } from "@goodfiles/kit";
import { create } from "zustand";
import { call, HostError, on, onFrame } from "../../core/bridge";
import { navigate, type Place } from "../../core/navigation";
import { markDrawn } from "../../core/perf";
import { breadcrumbsOf, childPath } from "./path";
import { Selection } from "./selection";

interface FolderState {
  /** The folder that everything below belongs to, `null` while no folder is on screen. */
  path: string | null;
  opened: ListingOpened | null;
  listing: Listing | null;
  /** Grows with every frame, so that drawing notices changes inside `listing`. */
  version: number;
  /** Opening takes long enough to say so. */
  loading: boolean;
  error: ErrorInfo | null;
  view: ViewSpec;
  /** Row that the keyboard is at. */
  current: number;
  selection: Selection;
  reveal: Reveal | null;
}

const nothing = {
  opened: null,
  listing: null,
  loading: false,
  error: null,
  current: 0,
  selection: Selection.none,
  reveal: { top: 0 },
} satisfies Partial<FolderState>;

export const useFolder = create<FolderState>(() => ({
  ...nothing,
  path: null,
  version: 0,
  view: {
    sort: "name",
    descending: false,
    foldersFirst: true,
    showHidden: false,
    collation: "pinyin",
    filter: "",
    group: null,
    showProtected: false,
    kinds: [],
    tags: [],
    modifiedAfterMs: null,
    modifiedBeforeMs: null,
  },
}));

type FolderPlace = Extract<Place, { kind: "folder" }>;

/** A wait shorter than this shows the previous folder instead of flashing. */
const PATIENCE_MS = 300;

const { getState, setState } = useFolder;
let request = 0;
let openedAt = 0;

/** Frames can arrive before the answer to `browse.open`. */
let early: Frame[] | null = null;

/** Entry of the last single choice, where a range starts. */
let anchor: number | null = null;

/** Where the reader was, by history entry. `name` alone selects that item. */
const places = new WeakMap<Place, { name: string | null; row?: number; top?: number }>();

const errorInfo = (error: unknown): ErrorInfo =>
  error instanceof HostError ? error.info : { code: "internal" };

/** Everything read is let go. A listing that is gone already is no problem. */
function release(): void {
  const { opened } = getState();
  if (opened) call("browse.close", { listing: opened.listing }).catch(() => undefined);
}

export async function openFolder(place: FolderPlace): Promise<void> {
  const { path } = place;
  const mine = ++request;
  openedAt = performance.now();
  early = [];
  if (getState().path === null) setState({ ...nothing, path });
  const slow = setTimeout(() => {
    release();
    setState({ ...nothing, path, loading: true });
  }, PATIENCE_MS);
  try {
    const opened = await call("browse.open", { path, view: getState().view });
    if (mine !== request) {
      call("browse.close", { listing: opened.listing }).catch(() => undefined);
      return;
    }
    const listing = new Listing(opened.listing);
    for (const frame of early ?? []) listing.apply(frame);
    release();
    anchor = null;
    setState(({ version }) => ({
      ...nothing,
      ...restored(listing, place),
      path,
      opened,
      listing,
      version: version + 1,
    }));
    if (listing.rows > 0) markDrawn("folder:first-screen", openedAt);
  } catch (error) {
    if (mine !== request) return;
    release();
    setState({ ...nothing, path, error: errorInfo(error) });
  } finally {
    clearTimeout(slow);
    if (mine === request) early = null;
  }
}

/** Current item and position from the last visit. */
function restored(listing: Listing, place: Place): Partial<FolderState> {
  const { name, row = 0, top } = places.get(place) ?? { name: null };
  if (name === null) return { reveal: { top: top ?? 0 } };
  let current = listing.entryAt(row)?.name === name ? row : -1;
  for (let i = 0; current < 0 && i < listing.rows; i++) {
    if (listing.entryAt(i)?.name === name) current = i;
  }
  const id = listing.idAt(current);
  if (id === null) return { reveal: { top: top ?? 0 } };
  return {
    current,
    selection: Selection.of([id]),
    reveal: top === undefined ? { row: current } : { top },
  };
}

/** Remembers the position in a folder that is about to be left. */
export function leaveFolder(place: FolderPlace, top: number): void {
  const { path, listing, current, selection } = getState();
  if (path !== place.path || !listing) return;
  const entry = listing.entryAt(current);
  const name = entry && selection.has(entry.id) ? entry.name : null;
  places.set(place, { name, row: current, top });
}

/** Nothing is read or kept while no folder is on screen. */
export function closeFolder(): void {
  request++;
  release();
  setState({ ...nothing, path: null });
}

export async function refresh(): Promise<void> {
  const { path, opened } = getState();
  if (path === null) return;
  if (!opened) return openFolder({ kind: "folder", path });
  try {
    await call("browse.refresh", { listing: opened.listing });
  } catch (error) {
    if (getState().opened !== opened) return;
    release();
    setState({ ...nothing, error: errorInfo(error) });
  }
}

export function setup(): void {
  onFrame((frame) => {
    const { listing, version, current, selection } = getState();
    if (!listing || frame.listing !== listing.id) {
      // Frames of a folder that was closed a moment ago are dropped.
      early?.push(frame);
      return;
    }
    const wasEmpty = listing.rows === 0;
    const id = listing.idAt(current);
    if (!listing.apply(frame)) return;
    setState({ version: version + 1 });
    if (frame.type === "order") follow(listing, id, selection);
    if (wasEmpty && listing.rows > 0) markDrawn("folder:first-screen", openedAt);
  });
  on("browse.progress", ({ listing, error }) => {
    if (error && listing === getState().listing?.id) setState({ error });
  });
}

/** Keeps the selected files selected, wherever they are now. */
function follow(listing: Listing, id: number | null, before: Selection): void {
  const selection = listing.complete ? before.within(listing.ids()) : before;
  const row = id !== null && before.has(id) ? listing.rowOf(id) : -1;
  const last = Math.max(listing.rows - 1, 0);
  setState({ selection, current: row >= 0 ? row : Math.min(getState().current, last) });
}

export async function sortBy(sort: SortKey): Promise<void> {
  const { view: before, opened } = getState();
  // Newest and largest first, names from A to Z.
  const descending = before.sort === sort ? !before.descending : sort !== "name";
  const view = { ...before, sort, descending };
  setState({ view });
  if (!opened) return;
  try {
    await call("browse.setView", { listing: opened.listing, view });
    const { selection, current } = getState();
    setState({ reveal: selection.size > 0 ? { row: current } : { top: 0 } });
  } catch (error) {
    setState({ view: before });
    throw error;
  }
}

export type SelectHow =
  /** Only this row. */
  | "only"
  /** This row in addition, or not any more. */
  | "toggle"
  /** Everything from the last single choice to this row. */
  | "range"
  /** Moves without selecting. */
  | "none";

export function select(to: number, how: SelectHow = "only"): void {
  const { listing, selection } = getState();
  if (!listing || listing.rows === 0) return;
  const row = Math.min(Math.max(to, 0), listing.rows - 1);
  const id = listing.idAt(row);
  if (id === null) return;
  const next = { current: row, reveal: { row } };
  if (how === "none") setState(next);
  else if (how === "range") {
    const from = anchor === null ? -1 : listing.rowOf(anchor);
    const start = from < 0 ? getState().current : from;
    anchor = listing.idAt(start);
    const ids = listing.ids(Math.min(start, row), Math.max(start, row) + 1);
    setState({ ...next, selection: Selection.of(ids) });
  } else {
    anchor = id;
    setState({ ...next, selection: how === "toggle" ? selection.toggled(id) : Selection.of([id]) });
  }
}

export function selectAll(): void {
  const { listing } = getState();
  if (listing) setState({ selection: Selection.of(listing.ids()) });
}

export function clearSelection(): void {
  setState({ selection: Selection.none });
}

/** Opens the folder at a row. Files open once `shell.open` exists. */
export function openRow(row: number): void {
  const { listing, path, opened } = getState();
  const entry = listing?.entryAt(row);
  if (path === null || entry?.kind !== "folder") return;
  navigate.to({ kind: "folder", path: childPath(opened?.path ?? path, entry.name) });
}

export const parentOf = (path: string) => breadcrumbsOf(path).at(-2)?.path ?? null;

export function openParent(): void {
  const { path, opened } = getState();
  const here = opened?.path ?? path ?? "";
  const parent = parentOf(here);
  if (parent === null) return;
  const place: Place = { kind: "folder", path: parent };
  places.set(place, { name: breadcrumbsOf(here).at(-1)?.label ?? null });
  navigate.to(place);
}
