// The page of recently used files: what it lists, what is selected, and where the keyboard is.
import type { RecentItem } from "@goodfiles/contracts";
import { create } from "zustand";
import { call, on } from "../../core/bridge";
import type { Place } from "../../core/navigation";
import { now } from "../../core/params";
import { useSettings } from "../../core/settings";
import type { Item } from "../home/open";
import { keepsRecent } from "../home/store";
import {
  type Arrangement,
  arrange,
  type Filter,
  type GroupId,
  groupKey,
  type Line,
  noFilter,
  toggled,
} from "./groups";

interface RecentState {
  /** The page is on screen. */
  open: boolean;
  /** The newest first, `null` until they are read. */
  files: readonly RecentItem[] | null;
  folders: readonly RecentItem[];
  /** How many files there are, also those that are still to be read. */
  total: number;
  failed: boolean;
  filter: Filter;
  closed: ReadonlySet<GroupId>;
  /** The three above as they are drawn. */
  view: Arrangement;
  /** Line that the keyboard is at. */
  current: string | null;
  selection: ReadonlySet<string>;
  /** The keyboard was used last to move around, so the current line is marked. */
  keyboard: boolean;
  /** Scrolls to the current line, once for each new object. */
  reveal: object | null;
  /** The dialog that asks before the list is cleared. */
  clearing: boolean;
}

const none: ReadonlySet<never> = new Set();
const nothing = {
  filter: noFilter,
  closed: none,
  current: null,
  selection: none,
  reveal: null,
  clearing: false,
} satisfies Partial<RecentState>;

export const useRecent = create<RecentState>(() => ({
  ...nothing,
  open: false,
  files: null,
  folders: [],
  total: 0,
  failed: false,
  view: arrange({ files: [], folders: [] }, noFilter, none, new Date()),
  keyboard: false,
}));
const { getState, setState } = useRecent;

/** Folders with a card of their own. */
const FOLDERS = 4;
/** Enough for the first screens. The rest follows once these are drawn. */
const FIRST = 200;

/** Where a range starts. */
let anchor: string | null = null;

/** The line that takes the place of one that is gone: the next one, or else the one before. */
function successor(before: Arrangement, after: Arrangement, key: string): string | null {
  const from = before.at.get(key) ?? 0;
  const { lines } = before;
  // The file is still there, only its group was closed.
  const group = lines[from]?.group;
  if (group && after.groups.some(({ id, open }) => id === group && !open)) return groupKey(group);
  const isLeft = (line: Line) => line.item !== null && after.at.has(line.key);
  return (lines.slice(from + 1).find(isLeft) ?? lines.slice(0, from).findLast(isLeft))?.key ?? null;
}

/** Draws other contents. What is selected and where the keyboard is go along with them. */
function show(change: Partial<RecentState>, gone = false): void {
  const before = getState();
  const next = { ...before, ...change };
  const view = arrange(
    { files: next.files ?? [], folders: next.folders },
    next.filter,
    next.closed,
    now(),
  );
  let { current, selection } = next;
  if (current !== null && !view.at.has(current)) current = successor(before.view, view, current);
  const kept = [...selection].filter((key) => view.at.has(key));
  if (kept.length < selection.size) {
    // The next one is selected when all of them are gone, but not when they are only out of sight.
    const moves = gone && kept.length === 0 && current?.startsWith("item:");
    selection = new Set(moves && current ? [current] : kept);
  }
  setState({ ...change, view, current, selection });
}

let request = 0;
async function load(): Promise<void> {
  const own = ++request;
  const [files, folders] = await Promise.allSettled([
    call("library.recent", {
      limit: Math.max(FIRST, getState().files?.length ?? 0),
      folders: false,
    }),
    call("library.recent", { limit: FOLDERS, folders: true }),
  ]);
  if (own !== request) return;
  const cards = folders.status === "fulfilled" ? { folders: folders.value.items } : {};
  if (files.status === "rejected") {
    // What was read before stays, it is still true enough.
    return show({ ...cards, failed: getState().files === null }, true);
  }
  const { items, total } = files.value;
  show({ ...cards, files: items, total, failed: false }, true);
  if (total <= items.length) return;
  const all = await call("library.recent", { limit: total, folders: false }).catch(() => null);
  if (all && own === request) show({ files: all.items, total: all.total });
}

let started = false;
function start(): void {
  if (started) return;
  started = true;
  void load();
  on("library.changed", ({ recent }) => {
    if (recent) void load();
  });
  useSettings.subscribe((settings, before) => {
    if (keepsRecent(settings) !== keepsRecent(before)) void load();
  });
}

export function retry(): void {
  setState({ failed: false });
  void load();
}

type Visit = Pick<RecentState, "filter" | "closed" | "current" | "selection"> & { top: number };

/** Where the reader was, by history entry. */
const visits = new WeakMap<Place, Visit>();

/** Returns the position to scroll to. */
export function enterRecent(place: Place): number {
  const { top = 0, ...visit } = visits.get(place) ?? {};
  anchor = null;
  show({ ...nothing, ...visit, open: true });
  if (started && getState().failed) retry();
  start();
  return top;
}

export function leaveRecent(place: Place, top: number): void {
  const { filter, closed, current, selection } = getState();
  visits.set(place, { filter, closed, current, selection, top });
  setState({ open: false, clearing: false });
}

/** Another day has begun. */
export const divideAgain = (): void => show({});
export const setFilter = (filter: Filter): void => show({ filter });

export function toggleGroup(id: GroupId, open?: boolean): void {
  const closed = new Set(getState().closed);
  if (open ?? closed.has(id)) closed.delete(id);
  else closed.add(id);
  show({ closed });
}

const lineAt = (key: string | null): Line | undefined => {
  const { view } = getState();
  return key === null ? undefined : view.lines[view.at.get(key) ?? -1];
};

/** The line that the keyboard is at, the first one until it is moved. */
export const currentLine = (): Line | undefined =>
  lineAt(getState().current) ?? getState().view.lines[0];

export type SelectHow =
  /** Only this one. */
  | "only"
  /** This one in addition, or not any more. */
  | "toggle"
  /** Everything from the last single choice to this one. */
  | "range"
  /** The same, in addition to what is selected. */
  | "addRange"
  /** Moves without selecting. */
  | "none";

/** Headings can be gone to, but not be selected. */
export function select(key: string, how: SelectHow = "only", reveal = false): void {
  const { view, selection } = getState();
  const to = view.at.get(key);
  if (to === undefined) return;
  const next: Partial<RecentState> = { current: key, ...(reveal && { reveal: {} }) };
  if (how === "range" || how === "addRange") {
    const from = view.at.get(anchor ?? currentLine()?.key ?? key) ?? to;
    anchor = view.lines[from]?.key ?? key;
    const range = view.lines
      .slice(Math.min(from, to), Math.max(from, to) + 1)
      .flatMap((line) => (line.item ? [line.key] : []));
    next.selection = new Set(how === "addRange" ? [...selection, ...range] : range);
  } else if (how !== "none") {
    anchor = key;
    const isItem = view.lines[to]?.item !== null;
    if (how === "only") next.selection = isItem ? new Set([key]) : none;
    else if (isItem) next.selection = toggled(selection, key);
  }
  setState(next);
}

export function selectAll(): void {
  const keys = getState().view.lines.flatMap(({ key, item }) => (item ? [key] : []));
  setState({ selection: new Set(keys) });
}

export function selectGroup(id: GroupId): void {
  if (getState().closed.has(id)) toggleGroup(id, true);
  const lines = getState().view.lines.filter(({ group, item }) => group === id && item);
  setState({ selection: new Set(lines.map(({ key }) => key)) });
}

export const clearSelection = (): void => setState({ selection: none });

/** In the order in which they are listed. */
export const selectedItems = (): Item[] => {
  const { view, selection } = getState();
  return view.lines.flatMap(({ key, item }) => (item && selection.has(key) ? [item] : []));
};

export const setKeyboard = (keyboard: boolean): void => {
  if (getState().keyboard !== keyboard) setState({ keyboard });
};

export const askToClear = (clearing: boolean): void => setState({ clearing });

/** Something is listed that can be cleared, whatever the filter hides. */
export const hasRecords = ({ files, folders }: RecentState): boolean =>
  (files?.length ?? 0) + folders.length > 0;
