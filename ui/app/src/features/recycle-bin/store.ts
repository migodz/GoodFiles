// What is in the recycle bins, and which of it is selected.
import type {
  ErrorInfo,
  Operation,
  OperationStatus,
  RecycleBin,
  RecycledItem,
  RecycledItems,
  RecycledQuery,
  RecycledSortKey,
  RecycleScope,
} from "@goodfiles/contracts";
import { create } from "zustand";
import { call, HostError, on } from "../../core/bridge";
import { useLocations } from "../../core/locations";
import { navigate } from "../../core/navigation";
import { notify, showError } from "../../core/notice";
import { parentPath, pathSteps } from "../operations/paths";
import {
  attempt,
  forgetFailures,
  type Outcome,
  selectWhenListed,
  tell,
} from "../operations/perform";
import type { Pictured } from "../operations/pictures";
import { isEnded } from "../operations/progress";
import { noticeId } from "../operations/progress-notice";
import { shortName } from "../operations/short-name";
import { useTasks } from "../operations/tasks";
import { showProperties } from "../properties/store";

/** The host returns at most so many at once. */
const PART = 200;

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

/** Being restored: they are not shown, unless that fails. */
const leaving = new Set<string>();
/** The same for whole drives, `null` for all of them. */
const leavingDrives = new Set<string | null>();

const follow = (): void =>
  setState({
    restoring: leavingDrives.size > 0,
    returning: leavingDrives.size > 0 || leaving.size > 0,
  });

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

/** The name of what was deleted begins with its drive. */
const isOn = (drive: string | null, { id }: RecycledItem): boolean =>
  drive === null || id.toLowerCase().startsWith(drive.toLowerCase());
const isLeaving = (item: RecycledItem): boolean =>
  leaving.has(item.id) || [...leavingDrives].some((drive) => isOn(drive, item));

export const scopeOf = (drive: string | null): RecycleScope =>
  drive === null ? { kind: "all" } : { kind: "drive", drive };

/** Answers to earlier questions are of no use any more. */
let latest = 0;

/** Reads all parts. With `keep`, the list on screen stays until the new one is complete. */
async function load(keep: boolean): Promise<void> {
  const own = ++latest;
  const { drive, sort, descending } = getState();
  const query: Omit<RecycledQuery, "after"> = {
    scope: scopeOf(drive),
    sort,
    descending,
    collation: "pinyin",
    filter: "",
    kinds: [],
    deletedAfterMs: null,
    deletedBeforeMs: null,
    limit: PART,
  };
  try {
    let after: string | null = null;
    let items: RecycledItem[] = [];
    do {
      const answer: RecycledItems = await call("ops.recycled", { ...query, after });
      if (own !== latest) return;
      items = [...items, ...answer.items.filter((item) => !isLeaving(item))];
      after = answer.next;
      if (!keep || after === null) show(items, after === null);
    } while (after !== null);
  } catch (error) {
    if (own !== latest) return;
    const info = error instanceof HostError ? error.info : { code: "internal" as const };
    setState({ error: info, complete: true });
  }
}

function show(items: readonly RecycledItem[], complete: boolean): void {
  const { selection, selectsAll, current, anchor, items: before } = getState();
  const kept = selectsAll ? idsOf(items) : complete ? keptOf(selection, items) : selection;
  // The keyboard stays with its item, or at its place when the item is gone.
  const rowOf = (row: number) => {
    const id = before[row]?.id;
    const at = id === undefined ? -1 : items.findIndex((item) => item.id === id);
    return at < 0 ? Math.min(row, Math.max(items.length - 1, 0)) : at;
  };
  const rows = { current: rowOf(current), anchor: rowOf(anchor) };
  setState({
    items,
    complete,
    error: null,
    selection: kept,
    selectsAll: selectsAll && !complete,
    ...rows,
  });
}

const idsOf = (items: readonly RecycledItem[]): ReadonlySet<string> =>
  new Set(items.map(({ id }) => id));

function keptOf(selection: ReadonlySet<string>, items: readonly RecycledItem[]) {
  if (selection.size === 0) return selection;
  return new Set(items.flatMap(({ id }) => (selection.has(id) ? [id] : [])));
}

let latestBins = 0;

async function loadBins(): Promise<void> {
  const own = ++latestBins;
  let bins: readonly RecycleBin[];
  try {
    ({ bins } = await call("ops.recycleBins"));
  } catch (error) {
    const info = error instanceof HostError ? error.info : { code: "internal" as const };
    if (own === latestBins) setState({ binsError: info });
    return;
  }
  // A later answer can be there already.
  if (own !== latestBins) return;
  const { drive } = getState();
  // A drive can be removed while its bin is open.
  const gone = drive !== null && !bins.some((bin) => bin.drive === drive);
  setState({ bins, binsError: null, ...(gone && { drive: null }) });
  if (gone) await load(false);
}

/** Reads the bins while the page is open. */
export function followBin(): () => void {
  setState({
    drive: null,
    items: [],
    complete: false,
    error: null,
    selection: new Set(),
    selectsAll: false,
    current: 0,
    anchor: 0,
  });
  void loadBins();
  void load(false);
  const stop = on("ops.recycleBinChanged", ({ drives }) => {
    void loadBins();
    const { drive } = getState();
    if (drive === null || drives.includes(drive)) void load(true);
  });
  return () => {
    latest++;
    stop();
  };
}

export function reload(): void {
  void loadBins();
  void load(false);
}

export function chooseDrive(drive: string | null): void {
  if (drive === getState().drive) return;
  // Never items of another drive, however long the answer takes, and never a part as if it were all.
  setState(({ items }) => ({
    drive,
    items: drive === null ? [] : items.filter((item) => isOn(drive, item)),
    complete: false,
    error: null,
    selection: new Set(),
    selectsAll: false,
    current: 0,
    anchor: 0,
  }));
  void load(drive !== null);
}

/** The same key again changes the direction. */
export function sortBy(sort: RecycledSortKey, descending?: boolean): void {
  const before = getState();
  const turned = before.sort === sort ? !before.descending : sort === "deleted" || sort === "size";
  setState({ sort, descending: descending ?? turned });
  void load(true);
}

export type SelectHow = "only" | "toggle" | "range" | "none";

export function select(row: number, how: SelectHow): void {
  const { items, selection, anchor } = getState();
  const at = Math.max(0, Math.min(row, items.length - 1));
  const id = items[at]?.id;
  if (id === undefined) return;
  if (how !== "none") setState({ selectsAll: false });
  if (how === "none") {
    setState({ current: at });
    return;
  }
  if (how === "range") {
    const [from, to] = [Math.min(anchor, at), Math.max(anchor, at)];
    const ids = items.slice(from, to + 1).map((item) => item.id);
    setState({ selection: new Set(ids), current: at });
    return;
  }
  const next = how === "only" ? new Set([id]) : new Set(selection);
  if (how === "toggle" && !next.delete(id)) next.add(id);
  setState({ selection: next, current: at, anchor: at });
}

export const selectAll = (): void =>
  setState(({ items, complete }) => ({ selection: idsOf(items), selectsAll: !complete }));
export const clearSelection = (): void => setState({ selection: new Set(), selectsAll: false });

/** In the order of the list. */
export const selectedOf = ({ items, selection }: Pick<Bin, "items" | "selection">) =>
  // Not by their number: while the list is read, both can be equal and mean different items.
  selection.size === 0 ? [] : items.filter(({ id }) => selection.has(id));

/** To where they were, or into `target`. */
export async function restore(
  ids: readonly string[],
  target: string | null = null,
): Promise<OperationStatus | null> {
  if (ids.length === 0) return null;
  const only = ids.length === 1 && getState().items.find(({ id }) => id === ids[0]);
  for (const id of ids) leaving.add(id);
  follow();
  hideLeaving();
  try {
    return await carryOut({ kind: "restore", items: [...ids], target }, only || null);
  } catch (error) {
    showError(error);
    return null;
  } finally {
    for (const id of ids) leaving.delete(id);
    follow();
    // Shows again what is still there.
    await Promise.all([load(true), loadBins()]);
  }
}

function hideLeaving(): void {
  const { items, current } = getState();
  const rest = items.filter((item) => !isLeaving(item));
  const row = Math.min(current, Math.max(rest.length - 1, 0));
  setState({
    items: rest,
    selection: new Set(),
    selectsAll: false,
    current: row,
    anchor: row,
  });
}

export async function restoreSelected(): Promise<void> {
  await restore([...getState().selection]);
}

export async function restoreTo(): Promise<void> {
  await restoreInto([...getState().selection]);
}

/** Everything on the chosen drives, also what has not been read yet. */
export async function restoreAll(): Promise<void> {
  const { drive, restoring } = getState();
  if (restoring) return;
  leavingDrives.add(drive);
  follow();
  hideLeaving();
  try {
    await carryOut({ kind: "restoreAll", scope: scopeOf(drive) });
  } catch (error) {
    showError(error);
  } finally {
    leavingDrives.delete(drive);
    await Promise.all([load(true), loadBins()]);
    follow();
  }
}

/** Says what came of it. */
async function carryOut(
  operation: Operation,
  only: RecycledItem | null = null,
): Promise<OperationStatus> {
  const outcome = await attempt(operation);
  const { status } = outcome;
  const [first] = status.failures;
  if (status.state === "cancelled") notify({ kind: "info", text: "recycle-bin.cancelled" });
  else if (only && first && status.failedItems === 1) {
    // Its folder was to be made again, on a drive that is gone or in a place that is protected.
    const noFolder = first.error.code === "notFound" || !only.originalFolderExists;
    notify({
      kind: "error",
      text: noFolder ? "recycle-bin.restoreFailed" : "recycle-bin.notRestored",
      values: { name: only.name },
      ...(!noFolder && { detail: `error.${first.error.code}` }),
      action: { text: "recycle-bin.chooseFolder", run: () => restoreInto([only.id], status) },
    });
  } else if (!tellWhere(outcome)) tell(operation, outcome);
  return status;
}

/** With the way there, when everything is back in one folder. */
function tellWhere({ status, created }: Outcome): boolean {
  const [first] = created;
  const isWhole = status.state === "done" && status.skippedItems === 0;
  if (!isWhole || first === undefined) return false;
  const folder = parentPath(first);
  const isHere = (path: string) => parentPath(path).toLowerCase() === folder.toLowerCase();
  if (!created.every(isHere)) return false;
  const run = () => {
    navigate.to({ kind: "folder", path: folder });
    selectWhenListed(created);
  };
  const name = shortName(first.slice(first.lastIndexOf("\\") + 1));
  const steps = pathSteps(folder, useLocations.getState().items);
  notify({
    id: noticeId(status.task),
    kind: "success",
    ...(created.length === 1
      ? {
          text: "recycle-bin.restoredOne",
          values: { name, folder: shortName(steps.at(-1) ?? folder) },
        }
      : { text: "operations.done.restored", values: { count: created.length } }),
    action: { text: "recycle-bin.showInFolder", run },
    adds: { to: `restored ${folder.toLowerCase()}`, many: "operations.done.restored" },
  });
  return true;
}

/** `failed` is the attempt that this one takes the place of. */
async function restoreInto(
  ids: readonly string[],
  failed: OperationStatus | null = null,
): Promise<void> {
  try {
    const { path } = await call("shell.pick", {
      kind: "folder",
      suggestedName: null,
      extensions: [],
    });
    if (!path) return;
    const status = await restore(ids, path);
    if (failed && status?.state === "done") await forgetFailures(failed);
  } catch (error) {
    showError(error);
  }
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

/** Windows then begins to delete the oldest items by itself. */
export const nearlyFull = ({ bytes, capacity }: RecycleBin): boolean =>
  capacity !== null && capacity > 0 && bytes > capacity * 0.9;

/** The dialog shows where they were. They can only be changed once they are restored. */
export function openSelected(): void {
  const items = selectedOf(getState());
  const [first] = items;
  if (!first) return;
  showProperties({
    items: items.map(({ id }) => ({ kind: "path", path: id })),
    count: items.length,
    name: first.name,
    path: first.originalPath,
    kind: first.kind,
    modifiedMs: 0,
    folder: parentPath(first.originalPath),
    hasFolder: items.some(({ kind }) => kind === "folder"),
    canWrite: false,
    inBin: true,
  });
}

/** What was deleted lies in the bin under its `id`, which is a path. */
export const picturedOf = ({ id, kind, deletedMs }: RecycledItem): Pictured => ({
  item: { kind: "path", path: id },
  id,
  kind,
  modifiedMs: deletedMs,
});
