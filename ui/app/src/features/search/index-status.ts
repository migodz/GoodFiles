// What the state of the index means for a search, and what can be done about it.
import type { IndexedLocation, IndexState, IndexStatus } from "@goodfiles/contracts";
import { create } from "zustand";
import { call, on } from "../../core/bridge";
import { confirm } from "../../core/confirm";
import { notify, showError } from "../../core/notice";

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
  /** As it is shown. */
  status: IndexStatus | null;
  /** As it is. */
  latest: IndexStatus | null;
  /** Locations that are indexed together, also those that are ready before the others. */
  batch: ReadonlySet<string>;
}

export const useIndex = create<Index>(() => ({ status: null, latest: null, batch: new Set() }));

/** Windows ignores the letter case of paths. The end marks where a name stops. */
const comparable = (path: string) => `${path.replace(/\\+$/, "")}\\`.toLowerCase();
const isInside = (path: string, folder: string) => comparable(path).startsWith(comparable(folder));

/** What is part of another location has its state, and is not counted again. */
const locationsOf = ({ locations }: IndexStatus): IndexedLocation[] =>
  locations.filter(({ enabled, partOf }) => enabled && partOf === null);

const UNFINISHED: ReadonlySet<IndexState> = new Set(["notIndexed", "building", "rebuilding"]);
/** Neither ready nor given up. */
const GOES_ON: ReadonlySet<IndexState> = new Set(["updating", "paused"]);
const isBusy = ({ state }: IndexedLocation) => UNFINISHED.has(state) || state === "updating";

/** The locations that a search in this folder looks at. */
const searchedIn = (status: IndexStatus, within: string | null): IndexedLocation[] =>
  locationsOf(status).filter(
    ({ path }) => within === null || isInside(within, path) || isInside(path, within),
  );

/** Whole percents, and `null` when a part of it has no estimate. */
function progressOf(locations: readonly IndexedLocation[], batch: Index["batch"]): number | null {
  const parts = locations.flatMap(({ path, state, progress }) => {
    if (UNFINISHED.has(state)) return [progress];
    return batch.has(path) && state === "ready" ? [1] : [];
  });
  const known = parts.filter((part) => part !== null);
  if (known.length < parts.length) return null;
  const sum = known.reduce((all, part) => all + part, 0);
  // Not a percent less because 0.29 is a little less than that.
  return Math.floor((sum / parts.length) * 100 + 1e-6) / 100;
}

/** What to say about a search in this folder, or everywhere. */
export function indexNotice(
  { status, batch }: Pick<Index, "status" | "batch">,
  within: string | null,
): Notice | null {
  if (!status) return null;
  if (within !== null && !locationsOf(status).some(({ path }) => isInside(within, path))) {
    return { kind: "notIndexed", folder: within };
  }
  const searched = searchedIn(status, within);
  if (searched.length === 0) return null;
  if (status.paused) return { kind: "paused" };
  const failed = searched.filter(({ state }) => state === "failed");
  if (failed.length > 0) return { kind: "failed", paths: failed.map(({ path }) => path) };
  if (searched.some(({ state }) => state === "rebuilding")) {
    return { kind: "rebuilding", progress: progressOf(searched, batch) };
  }
  return searched.some(isBusy) ? { kind: "updating" } : null;
}

/** Whether something that a search looks at is still on its way into the index. */
export const isIndexing = (
  status: IndexStatus,
  { within, contents }: { within: string | null; contents: boolean },
): boolean =>
  !status.paused &&
  (searchedIn(status, within).some(isBusy) || (contents && status.pendingContents > 0));

/** An update that is over sooner is not worth to be shown. */
const PATIENCE_MS = 300;

/** Locations that have only just begun, with the state that they are shown with until then. */
const held = new Map<string, { state: IndexState; timer: ReturnType<typeof setTimeout> }>();

function show(latest: IndexStatus): void {
  const { batch } = useIndex.getState();
  const locations = latest.locations.map((location) => {
    const before = held.get(location.path);
    return before ? { ...location, state: before.state } : location;
  });
  const status = { ...latest, locations };
  const working = locationsOf(status).filter(({ state }) => UNFINISHED.has(state));
  const together = working.length > 0 ? [...batch, ...working.map(({ path }) => path)] : [];
  useIndex.setState({ latest, status, batch: new Set(together) });
}

function receive(latest: IndexStatus): void {
  const shown = useIndex.getState().status?.locations ?? [];
  for (const location of latest.locations) {
    const { path } = location;
    const before = shown.find((each) => each.path === path);
    if (!isBusy(location)) {
      clearTimeout(held.get(path)?.timer);
      held.delete(path);
    } else if (before && !isBusy(before) && !held.has(path)) {
      const timer = setTimeout(() => {
        held.delete(path);
        show(useIndex.getState().latest ?? latest);
      }, PATIENCE_MS);
      held.set(path, { state: before.state, timer });
    }
  }
  show(latest);
}

let followed = false;

/** Reads it the first time that it is needed, and follows it from then on. */
export function followIndex(): void {
  if (!followed) on("search.indexStatusChanged", receive);
  followed = true;
  // Again, when it failed the last time. Without it, nothing is said about the index.
  if (!useIndex.getState().latest) {
    call("search.indexStatus").then(
      (status) => useIndex.getState().latest ?? receive(status),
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

let asking = false;
/** Its question stands above everything else. */
export const isAsking = (): boolean => asking;

/** Asks first. Without `paths`, all locations are meant. */
export async function askRebuild(paths: readonly string[] = []): Promise<void> {
  if (asking) return;
  asking = true;
  const yes = await confirm({
    title: "search.rebuildTitle",
    description: "search.rebuildDescription",
    confirm: "search.rebuild",
  });
  asking = false;
  if (yes) await rebuild(paths);
}

let stopWaiting: () => void = () => undefined;

/** Says when these locations are rebuilt, which can go on after a pause. Not when it has failed. */
function waitForRebuilt(paths: readonly string[]): () => void {
  const statesIn = (status: IndexStatus | null) =>
    new Map(status ? locationsOf(status).map(({ path, state }) => [path, state]) : []);
  const before = statesIn(useIndex.getState().latest);
  const targets = [...before.keys()].filter((path) =>
    // What is not connected is not rebuilt with the rest.
    paths.length > 0 ? paths.includes(path) : before.get(path) !== "offline",
  );
  // Each begins in its own time.
  const began = new Set<string>();
  const stop = useIndex.subscribe(({ latest }, { latest: last }) => {
    if (latest === last) return;
    const states = statesIn(latest);
    const left = targets.filter((path) => states.has(path));
    for (const path of left) if (states.get(path) !== before.get(path)) began.add(path);
    const isOver = (path: string) => {
      const state = states.get(path);
      return began.has(path) && state && !UNFINISHED.has(state) && !GOES_ON.has(state);
    };
    if (!left.every(isOver)) return;
    stop();
    if (left.length > 0 && left.every((path) => states.get(path) === "ready")) {
      notify({ kind: "info", text: "search.rebuilt" });
    }
  });
  return stop;
}

export async function rebuild(paths: readonly string[]): Promise<void> {
  stopWaiting();
  const stop = waitForRebuilt(paths);
  stopWaiting = stop;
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
      return { label: "search.rebuild", run: () => void askRebuild(notice.paths) };
    default:
      return null;
  }
}
