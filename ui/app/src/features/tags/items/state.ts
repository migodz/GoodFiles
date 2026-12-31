// The items of the tag on screen, and what is selected among them.
import { create } from "zustand";
import type { HostError } from "../../../core/bridge";
import { activeTab, placeOf } from "../../../core/navigation";
import type { Group, TagItem, TagView } from "./layout";

export const DEFAULT_VIEW: TagView = {
  mode: "gallery",
  sort: "modified",
  descending: true,
  byFolder: true,
  size: 2,
};

interface Shown {
  tag: string | null;
  /** False until there is something to show. */
  loaded: boolean;
  error: HostError | null;
  view: TagView;
  groups: readonly Group[];
  /** In the order on screen. */
  items: readonly TagItem[];
  /** Paths. */
  selection: ReadonlySet<string>;
  /** Where the keyboard is, and where a range begins. */
  current: number;
  anchor: number;
}

export const NOTHING: Shown = {
  tag: null,
  loaded: false,
  error: null,
  view: DEFAULT_VIEW,
  groups: [],
  items: [],
  selection: new Set(),
  current: 0,
  anchor: 0,
};

export const useTagItems = create<Shown>(() => NOTHING);
const { getState } = useTagItems;

const isOpen = (): boolean => placeOf(activeTab()).kind === "tag";
export const countSelected = (): number => (isOpen() ? getState().selection.size : 0);
/** In the order on screen. */
export const selectedItems = (): TagItem[] => {
  const { items, selection } = getState();
  return isOpen() ? items.filter(({ path }) => selection.has(path)) : [];
};

/** The tag on screen, and those of its items that a command is for, from when it started. */
export interface Tagged {
  tag: string | null;
  items: readonly TagItem[];
}
export const tagged = (): Tagged => ({ tag: getState().tag, items: selectedItems() });
