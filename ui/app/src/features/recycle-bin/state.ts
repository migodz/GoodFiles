// What the page of the recycle bin shows, and which of it is selected.
import type { ErrorInfo, RecycleBin, RecycledItem, RecycledSortKey } from "@goodfiles/contracts";
import { create } from "zustand";
import type { Moment } from "../operations/attention";
import { isEnded } from "../operations/progress";
import { useTasks } from "../operations/tasks";

interface Bin {
  /** `null` until the host has answered. */
  bins: readonly RecycleBin[] | null;
  /** Why the host could not tell. */
  binsError: ErrorInfo | null;
  /** Root folder of a drive, `null` for all of them. */
  drive: string | null;
  sort: RecycledSortKey;
  descending: boolean;
  /** In the order of the list; more of them follow until `complete`. */
  items: readonly RecycledItem[];
  complete: boolean;
  error: ErrorInfo | null;
  /** `RecycledItem::id` */
  selection: ReadonlySet<string>;
  /** What is still to be read is selected as well. */
  selectsAll: boolean;
  /** Everything on the chosen drives is being restored, and is not shown meanwhile. */
  restoring: boolean;
  /** Something is being restored from here, be it a single item. */
  returning: boolean;
  /** Row that the keyboard is at, and the one where a range begins. */
  current: number;
  anchor: number;
}

export const useBin = create<Bin>(() => ({
  bins: null,
  binsError: null,
  drive: null,
  sort: "deleted",
  descending: true,
  items: [],
  complete: false,
  error: null,
  selection: new Set(),
  selectsAll: false,
  restoring: false,
  returning: false,
  current: 0,
  anchor: 0,
}));

const { getState, setState } = useBin;

/**
 * Something is on its way out of the bin, whoever has started that: from here, by undoing, or in
 * another window. Emptying the bin now would delete it for good.
 */
export const isReturning = (): boolean =>
  getState().returning ||
  [...useTasks.getState().tasks.values()].some(
    // Undoing also brings back what was replaced.
    ({ status: { state, step, operation } }) =>
      !isEnded(state) && (step === "undo" || operation.kind === "restore"),
  );

export const idsOf = (items: readonly RecycledItem[]): ReadonlySet<string> =>
  new Set(items.map(({ id }) => id));

export const selectAll = (): void =>
  setState(({ items, complete }) => ({ selection: idsOf(items), selectsAll: !complete }));
export const clearSelection = (): void => setState({ selection: new Set(), selectsAll: false });

/** In the order of the list. */
export const selectedOf = ({ items, selection }: Pick<Bin, "items" | "selection">) =>
  // Not by their number: while the list is read, both can be equal and mean different items.
  selection.size === 0 ? [] : items.filter(({ id }) => selection.has(id));

/** What a command works on, from the moment in which it started. */
export interface Selected {
  items: readonly RecycledItem[];
  since: Moment;
}
export interface OfDrive {
  /** `null` for all of them. */
  drive: string | null;
  since: Moment;
}

export interface Usage {
  items: number;
  bytes: number;
}

/** What the title says about the chosen drives. */
export function usageOf({ bins, drive }: Pick<Bin, "bins" | "drive">): Usage {
  const usage = { items: 0, bytes: 0 };
  for (const bin of bins ?? []) {
    if (drive !== null && bin.drive !== drive) continue;
    usage.items += bin.items;
    usage.bytes += bin.bytes;
  }
  return usage;
}
