// What is indexed and what is left out, as the pages about the index and about privacy show it.
import type { IndexedLocation, IndexLocations, IndexStatus } from "@goodfiles/contracts";
import { create } from "zustand";
import { call, HostError, on } from "../../core/bridge";
import { notify, showError } from "../../core/notice";
import { oneAtATime } from "./one-at-a-time";
import { isSame, isWithin } from "./paths";

export interface IndexView {
  kind:
    | "none"
    | "paused"
    | "failed"
    | "rebuilding"
    | "building"
    | "updating"
    | "upToDate"
    | "offline";
  /** Whole percent, `null` while nobody can tell. */
  percent: number | null;
}

/** A change of the locations or of the excluded folders that the host has not confirmed yet. */
interface Edit {
  /** The folder that it is about. */
  path: string;
  /** Can be applied twice without harm. */
  change: (now: IndexLocations) => IndexLocations;
}

interface State {
  /** The last answer of the host. */
  host: IndexStatus | null;
  edits: readonly Edit[];
  /** The answer with all edits, which are shown at once. */
  status: IndexStatus | null;
  view: IndexView | null;
  /** Paths that are being indexed, and those that were finished since that began. */
  run: readonly string[];
  /** Paths of that run that a pause has stopped, until they go on. */
  halted: readonly string[];
  /** The index is being asked to pause, to go on or to start again. */
  asking: boolean;
  /** Message that says why the status could not be read. */
  unavailable: string | false;
}

export const useIndexStatus = create<State>(() => ({
  host: null,
  edits: [],
  status: null,
  view: null,
  run: [],
  halted: [],
  asking: false,
  unavailable: false,
}));
const { getState, setState } = useIndexStatus;

/** A location inside of another one that is switched on is counted there. */
export const countedIn = ({ locations }: IndexStatus): readonly IndexedLocation[] =>
  locations.filter(({ enabled, partOf }) => enabled && partOf === null);

const UNFINISHED: ReadonlySet<IndexedLocation["state"]> = new Set([
  "notIndexed",
  "building",
  "rebuilding",
  "paused",
]);
const isBuilding = ({ state }: IndexedLocation) => UNFINISHED.has(state);

/** `waiting` is true while some of the run is halted, although no location says so. */
export function runOf(
  status: IndexStatus,
  before: readonly string[],
  waiting = false,
): readonly string[] {
  const counted = countedIn(status);
  if (!waiting && !counted.some(isBuilding)) return [];
  return counted
    .filter((each) => isBuilding(each) || (each.state !== "offline" && before.includes(each.path)))
    .map(({ path }) => path);
}

function percentOf(status: IndexStatus, run: readonly string[]): number | null {
  const parts = countedIn(status).filter(({ path }) => run.includes(path));
  let sum = 0;
  for (const part of parts) {
    const done = isBuilding(part) ? part.progress : 1;
    if (done === null) return null;
    sum += done;
  }
  // Sums of fractions can end just below the whole number.
  return Math.floor((sum / parts.length) * 100 + 1e-6);
}

/** One that is rebuilt is `ready` while it is paused, and for a moment after that. */
function haltedOf(status: IndexStatus, before: Pick<State, "status" | "halted">) {
  const building = (from: IndexStatus) =>
    countedIn(from)
      .filter(isBuilding)
      .map(({ path }) => path);
  if (status.paused) {
    return before.status && !before.status.paused ? building(before.status) : before.halted;
  }
  const waiting = countedIn(status).filter((each) => each.state !== "offline" && !isBuilding(each));
  return before.halted.filter((path) => waiting.some((each) => each.path === path));
}

export function viewOf(status: IndexStatus, run: readonly string[]): IndexView {
  const counted = countedIn(status);
  const has = (...states: IndexedLocation["state"][]) =>
    counted.some(({ state }) => states.includes(state));
  const plain = (kind: IndexView["kind"]): IndexView => ({ kind, percent: null });
  if (status.paused) return plain("paused");
  if (counted.length === 0) return plain("none");
  if (has("failed")) return plain("failed");
  if (has("rebuilding")) return { kind: "rebuilding", percent: percentOf(status, run) };
  if (has("building", "notIndexed")) return { kind: "building", percent: percentOf(status, run) };
  if (has("updating")) return plain("updating");
  if (has("ready")) return plain("upToDate");
  // It goes on again, but the locations have not said so yet.
  return plain(has("paused") ? "paused" : "offline");
}

function withChange(status: IndexStatus, change: Edit["change"]): IndexStatus {
  const { locations, excluded } = change(status);
  const next = locations.map(({ path, enabled }): IndexedLocation => {
    const before = status.locations.find((each) => each.path === path);
    const base = before ?? {
      path,
      items: 0,
      progress: null,
      updatedMs: null,
      checkMinutes: null,
      partOf: null,
    };
    const starts = enabled && !before?.enabled;
    return { ...base, enabled, state: starts ? "notIndexed" : (before?.state ?? "notIndexed") };
  });
  const partOf = ({ path }: IndexedLocation): string | null =>
    next
      .filter((other) => other.enabled && !isSame(other.path, path) && isWithin(path, other.path))
      .toSorted((a, b) => a.path.length - b.path.length)[0]?.path ?? null;
  return {
    ...status,
    excluded,
    locations: next.map((each) => ({ ...each, partOf: partOf(each) })),
  };
}

/** An update that takes less than this is not mentioned. */
const SHORT_MS = 300;
const STAYS: ReadonlySet<IndexView["kind"]> = new Set(["upToDate", "building", "rebuilding"]);
let mention: ReturnType<typeof setTimeout> | undefined;

function show(view: IndexView): void {
  const before = getState().view;
  if (view.kind === "updating" && before && STAYS.has(before.kind)) {
    mention ??= setTimeout(() => {
      mention = undefined;
      setState({ view });
    }, SHORT_MS);
    return;
  }
  clearTimeout(mention);
  mention = undefined;
  if (view.kind !== before?.kind || view.percent !== before.percent) setState({ view });
}

function follow(changed: Partial<Pick<State, "host" | "edits">>): void {
  const before = getState();
  const { host, edits } = { ...before, ...changed };
  if (!host) {
    setState(changed);
    return;
  }
  const status = edits.reduce((now, { change }) => withChange(now, change), host);
  const halted = haltedOf(status, before);
  const run = runOf(status, before.run, halted.length > 0);
  setState({ ...changed, status, run, halted, unavailable: false });
  show(viewOf(status, run));
}

/** A location that a new index was asked for. */
interface Rebuilt {
  updatedMs: number | null;
  /** It was seen being read again. Only that tells the end of it from any other update. */
  began: boolean;
  done: boolean;
}
let rebuilding: Map<string, Rebuilt> | null = null;

/** Tells when the index that was asked for here is there. */
function followRebuilding(status: IndexStatus): void {
  if (!rebuilding) return;
  const all = [...rebuilding.values()];
  const counted = countedIn(status).filter(({ state }) => state !== "offline");
  const left: boolean[] = [];
  for (const { path, state, updatedMs } of counted) {
    const own = rebuilding.get(path);
    if (!own) continue;
    if (state === "failed" && own.began) {
      // The page says so as long as it is true.
      rebuilding = null;
      return;
    }
    if (status.paused) {
      // It is `ready` now without being so, and begins once more after that.
      if (!own.done) own.began = false;
    } else if (UNFINISHED.has(state)) {
      own.began = true;
      own.done = false;
    } else if (own.began) own.done = true;
    // Before any of them has begun, this is a usual update.
    if (!all.some(({ began }) => began)) own.updatedMs = updatedMs;
    left.push(own.done || (state === "ready" && updatedMs !== own.updatedMs));
  }
  if (status.paused || left.includes(false)) return;
  const done = all.some((each) => each.done);
  if (done) notify({ kind: "success", text: "settings.index.rebuilt" });
  if (done || left.length === 0) rebuilding = null;
}

function receive(host: IndexStatus): void {
  follow({ host });
  followRebuilding(host);
}

// Read with the first of the pages that need it, and then for as long as the application runs.
on("search.indexStatusChanged", receive);

export async function readIndexStatus(): Promise<void> {
  try {
    receive(await call("search.indexStatus"));
  } catch (error) {
    // What was known before is still the best answer.
    if (getState().host) return;
    const code = error instanceof HostError ? error.info.code : "internal";
    // The usual text leads to a switch in the settings, and there is none.
    const own = code === "unavailable" && "settings.index.status.unavailable";
    setState({ unavailable: own || `error.${code}` });
  }
}

/** Each change sends all locations and all excluded folders, so it has to know the last ones. */
const next = oneAtATime();

function edit(path: string, change: Edit["change"]): Promise<void> {
  const own: Edit = { path, change };
  follow({ edits: [...getState().edits, own] });
  return next(async () => {
    const { host } = getState();
    try {
      if (!host) throw new HostError({ code: "unavailable" });
      const { locations, excluded } = change(host);
      await call("search.setLocations", {
        locations: locations.map(({ path, enabled }) => ({ path, enabled })),
        excluded,
      });
      follow({ host: withChange(getState().host ?? host, change) });
    } catch (error) {
      showError(error, "notice.settingNotSaved");
    }
    // Tells which state the locations have now, also when something went wrong halfway.
    await readIndexStatus();
    follow({ edits: getState().edits.filter((each) => each !== own) });
  });
}

const others = <T>(all: readonly T[], path: string, pathOf: (each: T) => string): T[] =>
  all.filter((each) => !isSame(pathOf(each), path));
const byPath = ({ path }: { path: string }) => path;
const itself = (path: string) => path;

export const switchLocation = (path: string, enabled: boolean): Promise<void> =>
  edit(path, ({ locations, excluded }) => ({
    locations: locations.map((each) => (isSame(each.path, path) ? { ...each, enabled } : each)),
    excluded,
  }));

export const addLocation = (path: string): Promise<void> =>
  edit(path, ({ locations, excluded }) => ({
    locations: locations.some((each) => isSame(each.path, path))
      ? locations
      : [...locations, { path, enabled: true }],
    excluded,
  }));

export const removeLocation = (path: string): Promise<void> =>
  edit(path, ({ locations, excluded }) => ({
    locations: others(locations, path, byPath),
    excluded,
  }));

export const excludeFolder = (path: string): Promise<void> =>
  edit(path, ({ locations, excluded }) => ({
    locations,
    excluded: [...others(excluded, path, itself), path],
  }));

export const includeFolder = (path: string): Promise<void> =>
  edit(path, ({ locations, excluded }) => ({
    locations,
    excluded: others(excluded, path, itself),
  }));

async function ask(work: () => Promise<unknown>, failed: string): Promise<boolean> {
  setState({ asking: true });
  try {
    await work();
    return true;
  } catch (error) {
    showError(error, failed);
    return false;
  } finally {
    setState({ asking: false });
  }
}

export async function pauseIndexing(paused: boolean): Promise<void> {
  if (getState().asking) return;
  const work = () => call("search.pauseIndexing", { paused });
  if (!(await ask(work, "notice.settingNotSaved"))) return;
  const { host } = getState();
  if (host) follow({ host: { ...host, paused } });
}

/** Whether there is anything that could be read again. */
export const canRebuild = (status: IndexStatus): boolean =>
  countedIn(status).some(({ state }) => state !== "offline");

export async function rebuildIndex(): Promise<void> {
  const { host, asking } = getState();
  if (!host || asking) return;
  const work = () =>
    next(() => {
      // Not earlier, because changes that are written before it update the index as well. Not
      // later, because a small one can be there before the answer.
      const connected = countedIn(getState().host ?? host).filter(
        (each) => each.state !== "offline",
      );
      rebuilding = new Map(
        connected.map(({ path, updatedMs }) => [path, { updatedMs, began: false, done: false }]),
      );
      return call("search.rebuild", { paths: [] });
    });
  if (!(await ask(work, "settings.index.status.failed"))) rebuilding = null;
}
