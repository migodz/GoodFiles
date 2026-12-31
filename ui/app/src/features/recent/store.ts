// Reads what the page of recently used files lists, and moves the keyboard and the selection.
import { call, on } from "../../core/bridge";
import type { Place } from "../../core/navigation";
import { now } from "../../core/params";
import { useSettings } from "../../core/settings";
import { announce } from "../home/announcer";
import { refreshAnswers } from "../home/answers";
import { keepsRecent, onKeepsRecent } from "../home/keeps";
import {
  type Arrangement,
  arrange,
  type Filter,
  type GroupId,
  groupKey,
  isFiltering,
  type Line,
  toggled,
} from "./groups";
import { currentLine, nothing, type RecentState, useRecent } from "./state";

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

let keeps = true;
let request = 0;
async function load(): Promise<void> {
  const own = ++request;
  const known = getState().files?.length ?? 0;
  const read = (limit: number) => call("library.recent", { limit, folders: false });
  const [files, folders] = await Promise.allSettled([
    read(Math.max(FIRST, known)),
    call("library.recent", { limit: FOLDERS, folders: true }),
  ]);
  if (own !== request) return;
  const cards = folders.status === "fulfilled" ? { folders: folders.value.items } : {};
  if (files.status === "rejected") {
    // What was read before stays, it is still true enough, unless it was with the other setting.
    const before = getState().keeps === keeps ? getState().files : null;
    return show({ ...cards, keeps, files: before, failed: before === null }, true);
  }
  const { items, total } = files.value;
  const first = { ...cards, keeps, files: items, total, failed: false };
  const isPart = total > items.length;
  // A part of a list that is there already would take away what is selected in the rest.
  if (!isPart || known === 0) show(first, true);
  if (!isPart) return;
  const all = await read(total).catch(() => null);
  if (own === request) show({ ...first, ...(all && { files: all.items, total: all.total }) }, true);
}

/** Something has changed while the page was not on screen. */
let missed = false;
function follow(): void {
  if (getState().open) void load();
  else missed = true;
}

let started = false;
function start(): void {
  if (started) return;
  started = true;
  keeps = keepsRecent(useSettings.getState());
  setState({ keeps });
  void load();
  on("library.changed", ({ recent }) => {
    if (recent) follow();
  });
  onKeepsRecent((now) => {
    keeps = now;
    // What is not kept any more is not even seen for a moment.
    if (!getState().open) show({ keeps, files: null, folders: [], total: 0 });
    follow();
  });
}

export function retry(): void {
  setState({ failed: false });
  void load();
}

/** Reads all of it once more, also what is known about single files and folders. */
export function refreshRecent(): void {
  refreshAnswers();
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
  else if (missed) void load();
  missed = false;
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

/** Where nothing beside it tells how many are left. */
export function changeFilter(filter: Filter): void {
  setFilter(filter);
  const { files, folders } = getState().view;
  if (isFiltering(filter)) announce("recent.filterResults", { count: files + folders.length });
  else announce("recent.filterCleared");
}

export function toggleGroup(id: GroupId, open?: boolean): void {
  const closed = new Set(getState().closed);
  if (open ?? closed.has(id)) closed.delete(id);
  else closed.add(id);
  show({ closed });
}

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
    if (how === "only") next.selection = isItem ? new Set([key]) : nothing.selection;
    else if (isItem) next.selection = toggled(selection, key);
  }
  setState(next);
}

export function selectGroup(id: GroupId): void {
  if (getState().closed.has(id)) toggleGroup(id, true);
  const lines = getState().view.lines.filter(({ group, item }) => group === id && item);
  setState({ selection: new Set(lines.map(({ key }) => key)) });
}

export const setKeyboard = (keyboard: boolean): void => {
  if (getState().keyboard !== keyboard) setState({ keyboard });
};
