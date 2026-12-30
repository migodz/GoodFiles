// What the state of the index means for a search, and what can be done about it.
import type { IndexedLocation, IndexStatus } from "@goodfiles/contracts";
import { create } from "zustand";
import { call, on } from "../../core/bridge";
import { showError, showNotice } from "../../core/notice";

/** Something about a search that its reader has to know. */
export type Notice =
  /** The search ended early. */
  | { kind: "stopped" }
  | { kind: "skipped"; count: number }
  | { kind: "notIndexed"; folder: string }
  | { kind: "paused" }
  /** `paths`: the locations that could not be updated. */
  | { kind: "failed"; paths: readonly string[] }
  /** `progress` is from 0 to 1, when there is an estimate for all of it. */
  | { kind: "rebuilding"; progress: number | null }
  | { kind: "updating" };

interface Index {
  status: IndexStatus | null;
  /** Locations that are indexed together, also those that are ready before the others. */
  batch: ReadonlySet<string>;
}

export const useIndex = create<Index>(() => ({ status: null, batch: new Set() }));

/** Windows ignores the letter case of paths. The end marks where a name stops. */
const comparable = (path: string) => `${path.replace(/\\+$/, "")}\\`.toLowerCase();
const isInside = (path: string, folder: string) => comparable(path).startsWith(comparable(folder));

/** What is part of another location has its state, and is not counted again. */
const locationsOf = ({ locations }: IndexStatus): IndexedLocation[] =>
  locations.filter(({ enabled, partOf }) => enabled && partOf === null);

const isBuilt = ({ state }: IndexedLocation) => state === "building" || state === "rebuilding";
const isUnfinished = (location: IndexedLocation) =>
  isBuilt(location) || location.state === "notIndexed";
const isBusy = (location: IndexedLocation) =>
  isUnfinished(location) || location.state === "updating";

/** What to say about a search in this folder, or everywhere. */
export function indexNotice({ status, batch }: Index, within: string | null): Notice | null {
  if (!status) return null;
  const indexed = locationsOf(status);
  if (within !== null && !indexed.some(({ path }) => isInside(within, path))) {
    return { kind: "notIndexed", folder: within };
  }
  const searched = indexed.filter(
    ({ path }) => within === null || isInside(within, path) || isInside(path, within),
  );
  if (searched.length === 0) return null;
  if (status.paused) return { kind: "paused" };
  const failed = searched.filter(({ state }) => state === "failed");
  if (failed.length > 0) return { kind: "failed", paths: failed.map(({ path }) => path) };
  if (searched.some(({ state }) => state === "rebuilding")) {
    const parts = searched
      .filter((location) => isBuilt(location) || batch.has(location.path))
      .map((location) => (isBuilt(location) ? location.progress : 1));
    const known = parts.filter((part) => part !== null);
    const sum = known.reduce((all, part) => all + part, 0);
    return {
      kind: "rebuilding",
      progress: known.length < parts.length ? null : sum / parts.length,
    };
  }
  return searched.some(isBusy) ? { kind: "updating" } : null;
}

/** Nothing that is searched is still on its way into the index. */
export const isComplete = (status: IndexStatus, contents: boolean): boolean =>
  !locationsOf(status).some(isBusy) && !(contents && status.pendingContents > 0);

/** An update that is over sooner is not worth to be shown. */
const PATIENCE_MS = 300;

let latest: IndexStatus | null = null;
let patience: ReturnType<typeof setTimeout> | undefined;

function show(): void {
  clearTimeout(patience);
  patience = undefined;
  if (!latest) return;
  const status = latest;
  const working = locationsOf(status).filter(isUnfinished);
  const before = working.length > 0 ? useIndex.getState().batch : [];
  useIndex.setState({ status, batch: new Set([...before, ...working.map(({ path }) => path)]) });
}

function receive(status: IndexStatus): void {
  latest = status;
  const { status: before } = useIndex.getState();
  const begins = before !== null && isComplete(before, false) && locationsOf(status).some(isBusy);
  if (!begins) show();
  else patience ??= setTimeout(show, PATIENCE_MS);
}

let followed = false;

/** Reads it the first time that it is needed, and follows it from then on. */
export function followIndex(): void {
  if (!followed) on("search.indexStatusChanged", receive);
  followed = true;
  // Again, when it failed the last time. Without it, nothing is said about the index.
  if (!latest) {
    call("search.indexStatus").then(
      (status) => latest ?? receive(status),
      () => undefined,
    );
  }
}

/** Goes on after the user has paused it. */
export const resumeIndexing = (): Promise<unknown> =>
  call("search.pauseIndexing", { paused: false }).catch(showError);

/** From now on, the folder is searched like the others. */
export async function addToIndex(path: string): Promise<void> {
  try {
    // All locations are replaced, so none may be missing.
    const { locations, excluded } = await call("search.indexStatus");
    const others = locations.filter((each) => comparable(each.path) !== comparable(path));
    const kept = others.map((each) => ({ path: each.path, enabled: each.enabled }));
    await call("search.setLocations", {
      locations: [...kept, { path, enabled: true }],
      excluded,
    });
  } catch (error) {
    showError(error);
  }
}

/** Asks first, see rebuild-dialog.tsx. */
export const useRebuild = create<{ open: boolean; paths: readonly string[] }>(() => ({
  open: false,
  paths: [],
}));

/** Without `paths`, all locations are meant. */
export const askRebuild = (paths: readonly string[] = []): void =>
  useRebuild.setState({ open: true, paths });

export async function rebuild(): Promise<void> {
  const { paths } = useRebuild.getState();
  useRebuild.setState({ open: false });
  let began = false;
  const stop = useIndex.subscribe(({ status }) => {
    const states = status ? locationsOf(status).map(({ state }) => state) : [];
    if (states.includes("rebuilding")) began = true;
    else if (began) {
      stop();
      if (!states.includes("failed")) showNotice({ kind: "info", text: "search.rebuilt" });
    }
  });
  try {
    await call("search.rebuild", { paths: [...paths] });
  } catch (error) {
    stop();
    showError(error);
  }
}

/** What can be done about it: the message of the button, and what it does. */
export function remedyOf(
  notice: Notice,
  searchAgain: () => void,
): { label: string; run: () => void } | null {
  switch (notice.kind) {
    case "stopped":
      return { label: "search.retry", run: searchAgain };
    case "notIndexed":
      return { label: "search.addToIndex", run: () => void addToIndex(notice.folder) };
    case "paused":
      return { label: "search.resumeIndexing", run: () => void resumeIndexing() };
    case "failed":
      return { label: "search.rebuild", run: () => askRebuild(notice.paths) };
    default:
      return null;
  }
}
