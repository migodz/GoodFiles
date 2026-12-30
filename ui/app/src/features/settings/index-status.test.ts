import type { IndexedLocation, IndexLocations, IndexStatus } from "@goodfiles/contracts";
import { afterEach, beforeEach, expect, test, vi } from "vitest";
import { connect, type Transport } from "../../core/bridge";
import { useNotice } from "../../core/notice";
import {
  addLocation,
  excludeFolder,
  includeFolder,
  pauseIndexing,
  readIndexStatus,
  rebuildIndex,
  removeLocation,
  runOf,
  switchLocation,
  useIndexStatus,
  viewOf,
} from "./index-status";

const location = (path: string, more: Partial<IndexedLocation> = {}): IndexedLocation => ({
  path,
  enabled: true,
  state: "ready",
  items: 10,
  progress: null,
  updatedMs: 1,
  checkMinutes: null,
  partOf: null,
  ...more,
});
const statusOf = (locations: IndexedLocation[], more: Partial<IndexStatus> = {}): IndexStatus => ({
  locations,
  excluded: [],
  pendingContents: 0,
  paused: false,
  diskBytes: 0,
  ...more,
});

const kinds = (...states: IndexedLocation["state"][]) =>
  viewOf(statusOf(states.map((state, i) => location(`${i}:\\`, { state }))), []).kind;

test("the state that needs most attention is shown", () => {
  expect(kinds("ready", "offline", "updating", "building", "rebuilding", "failed")).toBe("failed");
  expect(kinds("ready", "updating", "building", "rebuilding")).toBe("rebuilding");
  expect(kinds("ready", "updating", "building")).toBe("building");
  // Not begun yet.
  expect(kinds("ready", "updating", "notIndexed")).toBe("building");
  expect(kinds("ready", "offline", "updating")).toBe("updating");
  expect(kinds("offline", "ready")).toBe("upToDate");
  expect(kinds("offline", "offline")).toBe("offline");
  expect(kinds()).toBe("none");
});

test("only locations that are switched on count, and a pause before everything", () => {
  const off = location("C:\\", { enabled: false, state: "failed" });
  expect(viewOf(statusOf([off, location("D:\\")]), []).kind).toBe("upToDate");
  expect(viewOf(statusOf([off]), []).kind).toBe("none");
  expect(viewOf(statusOf([off], { paused: true }), []).kind).toBe("paused");
  const failed = location("D:\\", { state: "failed" });
  expect(viewOf(statusOf([failed], { paused: true }), []).kind).toBe("paused");
});

test("the percentage is the mean of what is built in this run, rounded down", () => {
  const building = (path: string, progress: number | null) =>
    location(path, { state: "building", progress });
  const percent = (status: IndexStatus, before: readonly string[] = []) =>
    viewOf(status, runOf(status, before)).percent;
  // One that was ready before takes no part.
  const first = statusOf([location("C:\\"), building("D:\\", 0.5), building("E:\\", 0.259)]);
  expect(percent(first)).toBe(37);
  // One that is finished counts as whole.
  const later = statusOf([location("C:\\"), location("D:\\"), building("E:\\", 0.4)]);
  expect(percent(later, runOf(first, []))).toBe(70);
  expect(percent(statusOf([building("D:\\", 0.29)]))).toBe(29);
  expect(percent(statusOf([building("D:\\", 0.5), building("E:\\", null)]))).toBeNull();
  // Counted with the location around it.
  const inner = { ...building("D:\\Work", null), partOf: "D:\\" };
  expect(percent(statusOf([building("D:\\", 0.5), inner]))).toBe(50);
  // The next run starts from the beginning.
  expect(runOf(statusOf([location("D:\\")]), ["D:\\"])).toEqual([]);
});

/** The host, which answers only when it is told to. */
let host: IndexStatus;
let requests: { id: number; method: string; params: unknown }[] = [];
let receive: Parameters<Transport["start"]>[0];
const settled = async () => {
  for (let i = 0; i < 10; i++) await Promise.resolve();
};
async function answer(ok = true) {
  const request = requests.shift();
  if (!request) throw new Error("Nothing was asked");
  const { id, method, params } = request;
  if (ok && method === "search.setLocations") {
    const wanted = params as IndexLocations;
    const locations = wanted.locations.map(({ path, enabled }) => ({
      ...(host.locations.find((each) => each.path === path) ?? location(path)),
      enabled,
    }));
    host = { ...host, locations, excluded: wanted.excluded };
  }
  receive.message(ok ? { id, result: host } : { id, error: { code: "diskFull" } });
  await settled();
  return method;
}
async function answerAll() {
  while (requests.length > 0) await answer();
}
const tell = (change: Partial<IndexStatus>) => {
  host = { ...host, ...change };
  receive.message({ event: "search.indexStatusChanged", data: host });
};
const shown = () => {
  const { status } = useIndexStatus.getState();
  return {
    on: status?.locations.filter(({ enabled }) => enabled).map(({ path }) => path),
    excluded: status?.excluded,
  };
};
const said = () => {
  const { open, notice } = useNotice.getState();
  return open ? notice?.text : null;
};
const kind = () => useIndexStatus.getState().view?.kind;

beforeEach(async () => {
  vi.useFakeTimers();
  requests = [];
  host = statusOf([location("C:\\"), location("D:\\")], { excluded: ["D:\\Money"] });
  connect({
    start: (to) => {
      receive = to;
    },
    send: (request) => requests.push(request),
  });
  useNotice.setState({ notice: null, open: false });
  useIndexStatus.setState({ host: null, edits: [], status: null, view: null, run: [] });
  void readIndexStatus();
  await answerAll();
});
afterEach(() => vi.useRealTimers());

test("quick changes on both pages do not undo each other", async () => {
  void switchLocation("C:\\", false);
  void excludeFolder("D:\\Private");
  void addLocation("E:\\Photos");
  void includeFolder("D:\\Money");
  await settled();
  // All of them are shown at once, but written one after the other.
  expect(shown()).toEqual({ on: ["D:\\", "E:\\Photos"], excluded: ["D:\\Private"] });
  expect(requests).toHaveLength(1);
  await answerAll();
  expect(shown()).toEqual({ on: ["D:\\", "E:\\Photos"], excluded: ["D:\\Private"] });
  expect(host.excluded).toEqual(["D:\\Private"]);
  expect(useIndexStatus.getState().edits).toEqual([]);
});

test("a change that fails returns alone, and is not repeated by the next", async () => {
  void switchLocation("C:\\", false);
  void excludeFolder("D:\\Private");
  await settled();
  await answer(false);
  expect(said()).toBe("notice.settingNotSaved");
  await answerAll();
  expect(shown()).toEqual({ on: ["C:\\", "D:\\"], excluded: ["D:\\Money", "D:\\Private"] });
  expect(host.locations.every(({ enabled }) => enabled)).toBe(true);
});

test("what another window changed in the meantime stays", async () => {
  void excludeFolder("D:\\Private");
  void switchLocation("C:\\", false);
  await settled();
  tell({ excluded: ["D:\\Money", "D:\\Other"] });
  // The first was sent before that; the second one knows.
  await answer();
  tell({ excluded: ["D:\\Money", "D:\\Other", "D:\\Private"] });
  await answerAll();
  expect(host.excluded).toEqual(["D:\\Money", "D:\\Other", "D:\\Private"]);
  expect(shown().on).toEqual(["D:\\"]);
});

test("a folder within a location that is switched on belongs to it, and is itself again after", async () => {
  void addLocation("D:\\Work");
  await answerAll();
  const work = () => useIndexStatus.getState().status?.locations.find((l) => l.path === "D:\\Work");
  void switchLocation("D:\\", false);
  expect(work()).toMatchObject({ partOf: null, enabled: true });
  void switchLocation("D:\\", true);
  expect(work()).toMatchObject({ partOf: "D:\\", enabled: true });
  void removeLocation("D:\\Work");
  expect(work()).toBeUndefined();
  await settled();
  await answerAll();
  expect(work()).toBeUndefined();
});

test("an update that is done within 300 ms is not mentioned", async () => {
  const [first, second] = host.locations as [IndexedLocation, IndexedLocation];
  const updating = { locations: [{ ...first, state: "updating" as const }, second] };
  const ready = { locations: [first, second] };
  expect(kind()).toBe("upToDate");
  tell(updating);
  vi.advanceTimersByTime(250);
  tell(updating);
  expect(kind()).toBe("upToDate");
  tell(ready);
  vi.advanceTimersByTime(1000);
  expect(kind()).toBe("upToDate");
  tell(updating);
  vi.advanceTimersByTime(300);
  expect(kind()).toBe("updating");
  tell(ready);
  expect(kind()).toBe("upToDate");
});

test("whoever goes on with the index sees that at once", async () => {
  const [first] = host.locations as [IndexedLocation];
  void pauseIndexing(true);
  await answerAll();
  expect(kind()).toBe("paused");
  tell({ paused: true, locations: [{ ...first, state: "paused" }] });
  void pauseIndexing(false);
  await answerAll();
  tell({ paused: false, locations: [{ ...first, state: "updating" }] });
  expect(kind()).toBe("updating");
});

test("a new index says when it is there, once and only here", async () => {
  const all = (state: IndexedLocation["state"], more: Partial<IndexedLocation> = {}) => ({
    locations: host.locations.map((each) => ({ ...each, state, ...more })),
  });
  // Another window asked for it.
  tell(all("rebuilding"));
  tell(all("ready", { updatedMs: 2 }));
  expect(said()).toBeNull();
  void rebuildIndex();
  await settled();
  await answer();
  // Not begun yet.
  tell(all("ready"));
  expect(said()).toBeNull();
  tell(all("rebuilding", { progress: 0.5 }));
  const [first, second] = host.locations as [IndexedLocation, IndexedLocation];
  tell({ locations: [{ ...first, state: "ready" }, second] });
  expect(said()).toBeNull();
  tell(all("ready", { progress: null }));
  expect(said()).toBe("settings.index.rebuilt");
  useNotice.setState({ open: false });
  tell(all("rebuilding"));
  tell(all("ready"));
  expect(said()).toBeNull();
});

test("a new index says so also when it repairs one that failed", async () => {
  const [first, second] = host.locations as [IndexedLocation, IndexedLocation];
  tell({ locations: [{ ...first, state: "failed" }, second] });
  void rebuildIndex();
  await settled();
  await answer();
  tell({});
  tell({
    locations: [
      { ...first, state: "rebuilding" },
      { ...second, updatedMs: 2 },
    ],
  });
  tell({
    locations: [
      { ...first, updatedMs: 2 },
      { ...second, updatedMs: 2 },
    ],
  });
  expect(said()).toBe("settings.index.rebuilt");
});

test("a new index that fails is no success", async () => {
  void rebuildIndex();
  await settled();
  await answer();
  const [first, second] = host.locations as [IndexedLocation, IndexedLocation];
  tell({ locations: [{ ...first, state: "rebuilding" }, second] });
  tell({
    locations: [
      { ...first, state: "failed" },
      { ...second, updatedMs: 3 },
    ],
  });
  expect(kind()).toBe("failed");
  expect(said()).toBeNull();
  void rebuildIndex();
  await settled();
  await answer(false);
  expect(said()).toBe("settings.index.status.failed");
});
