// Reads what is in the recycle bins, and selects among it.
import type {
  RecycleBin,
  RecycledItem,
  RecycledItems,
  RecycledQuery,
  RecycledSortKey,
  RecycleScope,
} from "@goodfiles/contracts";
import { call, HostError, on } from "../../core/bridge";
import type { Pictured } from "../operations/pictures";
import { idsOf, useBin } from "./state";

/** The host returns at most so many at once. */
const PART = 200;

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

/** The name of what was deleted begins with its drive. */
const isOn = (drive: string | null, { id }: RecycledItem): boolean =>
  drive === null || id.toLowerCase().startsWith(drive.toLowerCase());
const isLeaving = (item: RecycledItem): boolean =>
  leaving.has(item.id) || [...leavingDrives].some((drive) => isOn(drive, item));

export const scopeOf = (drive: string | null): RecycleScope =>
  drive === null ? { kind: "all" } : { kind: "drive", drive };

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

/** Being restored. Afterwards, what is still there is shown again. */
export function hideItems(ids: readonly string[]): () => Promise<void> {
  for (const id of ids) leaving.add(id);
  follow();
  hideLeaving();
  return async () => {
    for (const id of ids) leaving.delete(id);
    follow();
    await Promise.all([load(true), loadBins()]);
  };
}

/** The same for everything on a drive, `null` for all of them. */
export function hideDrive(drive: string | null): () => Promise<void> {
  leavingDrives.add(drive);
  follow();
  hideLeaving();
  return async () => {
    leavingDrives.delete(drive);
    await Promise.all([load(true), loadBins()]);
    follow();
  };
}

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

/** Windows then begins to delete the oldest items by itself. */
export const nearlyFull = ({ bytes, capacity }: RecycleBin): boolean =>
  capacity !== null && capacity > 0 && bytes > capacity * 0.9;

/** What was deleted lies in the bin under its `id`, which is a path. */
export const picturedOf = ({ id, kind, deletedMs }: RecycledItem): Pictured => ({
  item: { kind: "path", path: id },
  id,
  kind,
  modifiedMs: deletedMs,
});
