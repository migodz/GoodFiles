// What the page of recently used files shows. It is loaded with the application, because the
// commands depend on it; what changes it comes with the page.
import type { RecentItem } from "@goodfiles/contracts";
import { create } from "zustand";
import type { Item } from "../home/open";
import type { Arrangement, Filter, GroupId, Line } from "./groups";

export interface RecentState {
  /** The page is on screen. */
  open: boolean;
  /** Whether files and folders are written down. Changes together with what is read. */
  keeps: boolean;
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

export const noFilter: Filter = { types: none, period: null };

/** A page that was not used yet. */
export const nothing = {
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
  keeps: true,
  files: null,
  folders: [],
  total: 0,
  failed: false,
  view: { folders: [], groups: [], lines: [], at: new Map(), files: 0 },
  keyboard: false,
}));
const { getState, setState } = useRecent;

const lineAt = (key: string | null): Line | undefined => {
  const { view } = getState();
  return key === null ? undefined : view.lines[view.at.get(key) ?? -1];
};

/** The line that the keyboard is at, the first one until it is moved. */
export const currentLine = (): Line | undefined =>
  lineAt(getState().current) ?? getState().view.lines[0];

/** In the order in which they are listed. */
export const selectedItems = (): Item[] => {
  const { view, selection } = getState();
  return view.lines.flatMap(({ key, item }) => (item && selection.has(key) ? [item] : []));
};

export function selectAll(): void {
  const keys = getState().view.lines.flatMap(({ key, item }) => (item ? [key] : []));
  setState({ selection: new Set(keys) });
}

export const clearSelection = (): void => setState({ selection: none });

export const askToClear = (clearing: boolean): void => setState({ clearing });

/** Something is listed that can be cleared, whatever the filter hides. */
export const hasRecords = ({ files, folders }: RecentState): boolean =>
  (files?.length ?? 0) + folders.length > 0;
