// The folder on screen. Rows are read from `listing` while drawing, without waiting.
import type {
  ErrorInfo,
  Frame,
  ListingOpened,
  ListingProgress,
  SortKey,
  ViewSpec,
} from "@goodfiles/contracts";
import { Listing } from "@goodfiles/contracts";
import type { Reveal } from "@goodfiles/kit";
import { create } from "zustand";
import { call, HostError, on, onFrame } from "../../core/bridge";
import { features } from "../../core/feature";
import { activeTab, navigate, type Place, placeOf } from "../../core/navigation";
import { showError } from "../../core/notice";
import { markDrawn } from "../../core/perf";
import { noSelection, useSelection } from "../../core/selection";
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
  /** The keyboard was used last to move around, so the current row is marked. */
  keyboard: boolean;
  /** `id` of the view that was chosen for a folder, by its path. */
  views: ReadonlyMap<string, string>;
}

const nothing = {
  opened: null,
  listing: null,
  loading: false,
  error: null,
  current: 0,
  selection: Selection.none,
  reveal: null,
} satisfies Partial<FolderState>;

export const useFolder = create<FolderState>(() => ({
  ...nothing,
  path: null,
  version: 0,
  keyboard: false,
  views: new Map(),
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

/** What arrives before the answer to `browse.open`, `null` while nothing is opened. */
let early: { frames: Frame[]; errors: Map<number, ErrorInfo | null> } | null = null;
let patience: ReturnType<typeof setTimeout> | undefined;

/** Entry of the last single choice, where a range starts. */
let anchor: number | null = null;

interface Visit {
  /** Names of the selected items. */
  selected: ReadonlySet<string>;
  /** Item that the keyboard was at, and its row then. */
  current: string | null;
  row: number;
  /** Missing when the folder was never on screen: the current item is shown then. */
  top?: number;
  /** The view that this position is in. */
  view?: string | undefined;
}

/** The place that was asked for last, and the one whose items are on screen. */
let wanted: FolderPlace | null = null;
let shown: FolderPlace | null = null;
/**
 * What of its earlier visit is still restored while the items arrive. Whoever scrolls or
 * selects meanwhile has chosen otherwise, and that stays.
 */
let returning: { position: boolean; selection: boolean } | null = null;
export const chosePosition = (): void => {
  if (returning) returning.position = false;
};
const choseItems = (): void => {
  if (returning) returning.selection = false;
};

/** Where the reader was, by history entry. */
const visits = new WeakMap<Place, Visit>();

/** The position, unless the folder is shown in another way by now. */
const topOf = (place: Place): number | undefined => {
  const { top, view } = visits.get(place) ?? {};
  return place.kind === "folder" && getState().views.get(place.path) === view ? top : undefined;
};

/** The error to show after a report. One that is over goes only when everything is there. */
const errorAfter = (before: ErrorInfo | null, { error, complete }: ListingProgress) =>
  error ?? (complete ? null : before);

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
  wanted = place;
  openedAt = performance.now();
  early = { frames: [], errors: new Map() };
  if (getState().path === null) setState({ ...nothing, path });
  clearTimeout(patience);
  patience = setTimeout(() => {
    release();
    setState({ ...nothing, path, loading: true });
  }, PATIENCE_MS);
  try {
    const { view } = getState();
    const opened = await call("browse.open", { path, view });
    if (mine !== request) {
      call("browse.close", { listing: opened.listing }).catch(() => undefined);
      return;
    }
    // From here on the folder is on screen, whatever else is still being asked.
    clearTimeout(patience);
    const listing = new Listing(opened.listing);
    for (const frame of early?.frames ?? []) listing.apply(frame);
    const error = early?.errors.get(opened.listing) ?? null;
    early = null;
    release();
    anchor = null;
    shown = place;
    const comesBack = visits.has(place) && !listing.complete;
    returning = comesBack ? { position: true, selection: true } : null;
    setState(({ version }) => ({
      ...nothing,
      reveal: { top: 0 },
      ...restored(listing, place),
      path,
      opened,
      listing,
      error,
      version: version + 1,
    }));
    if (listing.rows > 0) markDrawn("folder:first-screen", openedAt);
    // Sorted in another way while this folder was being read.
    const { view: chosen } = getState();
    if (chosen === view) return;
    chosePosition();
    await showView(opened).catch(() => {
      // The items stay, in the order in which they came.
      if (getState().opened === opened && getState().view === chosen) setState({ view });
    });
  } catch (error) {
    if (mine !== request) return;
    release();
    setState({ ...nothing, path, error: errorInfo(error) });
  } finally {
    if (mine === request) {
      clearTimeout(patience);
      early = null;
    }
  }
}

/** Selection, current item and position from the last visit. */
function restored(listing: Listing, place: Place): Partial<FolderState> {
  const visit = visits.get(place);
  if (!visit) return {};
  const { selected, current: name, row } = visit;
  const top = topOf(place);
  const selection = selected.size > 0 ? Selection.of(listing.find(selected)) : Selection.none;
  let current = Math.min(row, Math.max(listing.rows - 1, 0));
  if (name !== null && listing.entryAt(current)?.name !== name) {
    const [id] = listing.find(new Set([name]));
    if (id !== undefined) current = listing.rowOf(id);
  }
  return { selection, current, reveal: top === undefined ? { row: current } : { top } };
}

/** With every part of a folder that was seen before. */
function goOnRestoring(listing: Listing, place: Place, still: NonNullable<typeof returning>): void {
  if (listing.complete) {
    returning = null;
    // Looked up only when needed: there can be 100,000 names.
    const top = topOf(place);
    const fromTop = top === undefined ? null : { reveal: { top } };
    const { reveal, ...items } = still.selection || !fromTop ? restored(listing, place) : fromTop;
    if (still.selection) setState(items);
    if (still.position && reveal) setState({ reveal });
  } else if (still.position) {
    // As far down as the items reach by now.
    const top = topOf(place);
    if (top !== undefined) setState({ reveal: { top } });
  }
}

/** Remembers the position in a folder that is about to be left. */
export function leaveFolder(place: FolderPlace, top: number): void {
  const { listing, current: row, selection, views } = getState();
  if (place !== shown || !listing) return;
  // What could not be restored yet is still true the next time.
  const before = visits.get(place);
  const items = (returning?.selection && before) || {
    selected: listing.names(selection.in(listing.ids())),
    current: listing.entryAt(row)?.name ?? null,
    row,
  };
  visits.set(place, {
    ...items,
    ...(returning?.position
      ? before?.top !== undefined && { top: before.top, view: before.view }
      : { top, view: views.get(place.path) }),
  });
}

/** Nothing is read or kept while no folder is on screen. */
export function closeFolder(): void {
  request++;
  clearTimeout(patience);
  early = null;
  release();
  setState({ ...nothing, path: null });
}

/** The refresh that is running. More requests meanwhile lead to one more reading at most. */
let running: { opened: ListingOpened; again: boolean } | null = null;

/** With these, what was read before is not there for this user any more. */
const GONE: ReadonlySet<string> = new Set(["notFound", "notAFolder", "accessDenied"]);

export async function refresh(): Promise<void> {
  const { path, opened } = getState();
  // A folder that is being opened is read anyway.
  if (path === null || early) return;
  if (!opened) return openFolder(wanted ?? { kind: "folder", path });
  if (running?.opened === opened) {
    running.again = true;
    return;
  }
  const mine = { opened, again: true };
  running = mine;
  try {
    while (mine.again && getState().opened === opened) {
      mine.again = false;
      if (getState().error) setState({ error: null });
      await call("browse.refresh", { listing: opened.listing });
      if (running !== mine) return;
    }
  } catch (reason) {
    // Stopped meanwhile, and perhaps started again.
    if (running !== mine || getState().opened !== opened) return;
    const error = errorInfo(reason);
    if (getState().listing?.rows && !GONE.has(error.code)) return setState({ error });
    release();
    setState({ ...nothing, error });
  } finally {
    if (running === mine) running = null;
  }
}

/** What was read so far stays. The host answers with a report that says `cancelled`. */
export async function stopReading(): Promise<void> {
  const { path, opened, loading } = getState();
  running = null;
  if (opened) await call("browse.stop", { listing: opened.listing });
  else if (loading) {
    // The host has not given it a number yet. It is let go when the answer comes.
    request++;
    early = null;
    setState({ ...nothing, path, error: { code: "cancelled" } });
  }
}

/** Items of the folder on screen are still to come. */
export const isReading = ({ listing, error, loading }: FolderState): boolean =>
  loading || (listing?.complete === false && error === null);

/** Keys that move around or open something. */
const MOVES = /^(Arrow|Page|Home$|End$|Enter$|Tab$| $)/;

/** Tells other features what is selected, whichever page they are written for. */
function tellSelection({ opened, listing, selection }: FolderState): void {
  if (!opened || !listing) {
    useSelection.setState(noSelection);
    return;
  }
  const ids = () => selection.in(listing.ids());
  useSelection.setState({
    folder: opened.path,
    capabilities: opened.capabilities,
    count: selection.size,
    entries: (most) =>
      Array.from(ids().subarray(0, most), (id) => listing.entry(id)).filter((e) => e !== null),
    refs: () => Array.from(ids(), (entry) => ({ kind: "entry", listing: opened.listing, entry })),
  });
}

export function setup(): void {
  useFolder.subscribe((now, before) => {
    if (now.selection !== before.selection || now.opened !== before.opened) tellSelection(now);
  });
  onFrame((frame) => {
    const { listing, version, current, selection } = getState();
    if (!listing || frame.listing !== listing.id) {
      // Frames of a folder that was closed a moment ago are dropped.
      early?.frames.push(frame);
      return;
    }
    const wasEmpty = listing.rows === 0;
    const id = listing.idAt(current);
    if (!listing.apply(frame)) return;
    setState({ version: version + 1 });
    if (frame.type === "order") {
      follow(listing, id, selection);
      if (returning && shown) goOnRestoring(listing, shown, returning);
    }
    if (wasEmpty && listing.rows > 0) markDrawn("folder:first-screen", openedAt);
  });
  // After the list has handled the key, which depends on what was marked before.
  addEventListener("keydown", ({ key }) => {
    if (MOVES.test(key)) setState({ keyboard: true });
  });
  addEventListener("pointerdown", () => setState({ keyboard: false }), { capture: true });
  on("browse.progress", (progress) => {
    const { listing, error } = getState();
    if (progress.listing === listing?.id) {
      const next = errorAfter(error, progress);
      if (next !== error) setState({ error: next });
    } else if (early) {
      const before = early.errors.get(progress.listing) ?? null;
      early.errors.set(progress.listing, errorAfter(before, progress));
    }
  });
}

/** Keeps the selected files selected, wherever they are now. */
function follow(listing: Listing, id: number | null, before: Selection): void {
  const selection = listing.complete ? before.within(listing.ids()) : before;
  const row = id !== null && before.has(id) ? listing.rowOf(id) : -1;
  const last = Math.max(listing.rows - 1, 0);
  setState({ selection, current: row >= 0 ? row : Math.min(getState().current, last) });
}

/** Direction that sorting by this key leads to: names from A to Z, newest and largest first. */
export const descendingNext = (view: ViewSpec, sort: SortKey): boolean =>
  view.sort === sort ? !view.descending : sort !== "name";

export async function sortBy(sort: SortKey): Promise<void> {
  const { view: before, opened } = getState();
  // The old position means nothing in another order.
  chosePosition();
  const view = { ...before, sort, descending: descendingNext(before, sort) };
  setState({ view });
  if (!opened) return;
  try {
    await showView(opened);
  } catch (error) {
    if (getState().opened !== opened) return;
    if (getState().view === view) setState({ view: before });
    throw error;
  }
}

async function showView(opened: ListingOpened): Promise<void> {
  await call("browse.setView", { listing: opened.listing, view: getState().view });
  if (getState().opened !== opened) return;
  const { selection, current } = getState();
  setState({ reveal: selection.size > 0 ? { row: current } : { top: 0 } });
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

/** Scrolls to the row that the keyboard is at. */
export const revealCurrent = (): void => setState(({ current }) => ({ reveal: { row: current } }));

/**
 * With `reveal`, scrolls to the row. A row under the pointer stays where it is, so that a
 * second click reaches it too.
 */
export function select(to: number, how: SelectHow = "only", reveal = false): void {
  const { listing, selection } = getState();
  if (!listing || listing.rows === 0) return;
  const row = Math.min(Math.max(to, 0), listing.rows - 1);
  const id = listing.idAt(row);
  if (id === null) return;
  returning = null;
  const next: Partial<FolderState> = { current: row };
  if (reveal) next.reveal = { row };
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
  choseItems();
  if (listing) setState({ selection: Selection.of(listing.ids()) });
}

export function clearSelection(): void {
  choseItems();
  setState({ selection: Selection.none });
}

/** Opens what is at a row: a folder here, a file with a feature or in its application. */
export function openRow(row: number): void {
  const { listing, path: folder, opened } = getState();
  const entry = listing?.entryAt(row);
  if (folder === null || !entry) return;
  const { name } = entry;
  const path = childPath(opened?.path ?? folder, name);
  if (entry.kind === "folder") navigate.to({ kind: "folder", path });
  else if (!features().some((feature) => feature.openFile?.({ path, name, row }))) {
    call("shell.open", { items: [{ kind: "path", path }], app: null })
      .then(() => call("library.recordOpened", { paths: [path] }).catch(() => undefined))
      .catch(showError);
  }
}

export const parentOf = (path: string) => breadcrumbsOf(path).at(-2)?.path ?? null;

export function openParent(): void {
  const place = placeOf(activeTab());
  if (place.kind !== "folder") return;
  // Not of the folder on screen, which can be one that was left a moment ago.
  const here = (place === shown && getState().opened?.path) || place.path;
  const parent = parentOf(here);
  if (parent === null) return;
  const above: Place = { kind: "folder", path: parent };
  const name = breadcrumbsOf(here).at(-1)?.label ?? "";
  visits.set(above, { selected: new Set([name]), current: name, row: 0 });
  navigate.to(above);
}
