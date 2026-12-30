import type { IndexedLocation, IndexState, IndexStatus } from "@goodfiles/contracts";
import { expect, test, vi } from "vitest";
import { connect } from "../../core/bridge";
import { useNotice } from "../../core/notice";
import {
  addToIndex,
  askRebuild,
  followIndex,
  indexNotice,
  isIndexing,
  rebuild,
  useIndex,
} from "./index-status";

const asked: { id: number; method: string; params: unknown }[] = [];
let receive: (data: unknown) => void = () => undefined;
connect({
  send: (message) => asked.push(message as (typeof asked)[number]),
  start: (to) => {
    receive = to.message;
  },
});

const at = (path: string, state: IndexState, more = {}): IndexedLocation => ({
  path,
  enabled: true,
  state,
  items: 1,
  progress: null,
  updatedMs: 1,
  checkMinutes: null,
  partOf: null,
  ...more,
});

const status = (locations: IndexedLocation[], more = {}): IndexStatus => ({
  locations,
  excluded: [],
  pendingContents: 0,
  paused: false,
  diskBytes: 1,
  ...more,
});

const notice = (
  within: string | null,
  locations: IndexedLocation[],
  more = {},
  batch: string[] = [],
) => indexNotice({ status: status(locations, more), batch: new Set(batch) }, within);

test("nothing is said while all is well, or as long as nothing is known", () => {
  expect(notice(null, [at("C:\\", "ready")])).toBeNull();
  expect(notice("c:\\Work", [at("C:\\", "ready")])).toBeNull();
  expect(notice(null, [])).toBeNull();
  expect(notice(null, [at("C:\\", "offline")])).toBeNull();
  expect(indexNotice({ status: null, batch: new Set() }, "C:\\")).toBeNull();
});

test("a folder is not indexed unless a location that is switched on contains it", () => {
  const folder = "D:\\Work";
  expect(notice(folder, [at("C:\\", "ready")])).toEqual({ kind: "notIndexed", folder });
  expect(notice(folder, [at("D:\\", "ready", { enabled: false })])).toMatchObject({
    kind: "notIndexed",
  });
  // The name only begins alike, and what is inside is only a part.
  expect(notice(folder, [at("D:\\Wor", "ready")])).toMatchObject({ kind: "notIndexed" });
  expect(notice(folder, [at("D:\\Work\\Old", "ready")])).toMatchObject({ kind: "notIndexed" });
  expect(notice(folder, [at("d:\\work", "ready")])).toBeNull();
});

test("only locations count that the search looks at", () => {
  const all = [at("C:\\", "failed"), at("D:\\", "ready"), at("E:\\Photos", "updating")];
  expect(notice("D:\\Work", all)).toBeNull();
  expect(notice("C:\\Work", all)).toEqual({ kind: "failed", paths: ["C:\\"] });
  expect(notice(null, all)).toEqual({ kind: "failed", paths: ["C:\\"] });
  expect(notice(null, all.slice(1))).toEqual({ kind: "updating" });
  expect(notice(null, [at("C:\\", "failed", { enabled: false })])).toBeNull();
});

test("the most important state is the one that is said", () => {
  const all = [at("C:\\", "updating"), at("D:\\", "rebuilding"), at("E:\\", "failed")];
  expect(notice(null, all, { paused: true })).toEqual({ kind: "paused" });
  expect(notice(null, all)?.kind).toBe("failed");
  expect(notice(null, all.slice(0, 2))?.kind).toBe("rebuilding");
  expect(notice(null, [at("C:\\", "notIndexed")])).toEqual({ kind: "updating" });
});

test("the progress counts what is rebuilt together, and is unknown when a part of it is", () => {
  const half = at("C:\\", "rebuilding", { progress: 0.5 });
  const progress = (others: IndexedLocation[], batch: string[] = []) =>
    notice(null, [half, ...others], {}, batch);
  expect(progress([])).toEqual({ kind: "rebuilding", progress: 0.5 });
  // Ready before, and ready since then.
  expect(progress([at("D:\\", "ready")])).toMatchObject({ progress: 0.5 });
  expect(progress([at("D:\\", "ready")], ["C:\\", "D:\\"])).toMatchObject({ progress: 0.75 });
  expect(progress([at("D:\\", "rebuilding")])).toMatchObject({ progress: null });
  const part = at("C:\\Work", "rebuilding", { progress: 0.5, partOf: "C:\\" });
  expect(progress([part])).toMatchObject({ progress: 0.5 });
});

test("only what a search looks at has to be indexed", () => {
  const all = status([at("C:\\", "ready"), at("D:\\", "building")], { pendingContents: 3 });
  const names = (within: string | null) => isIndexing(all, { within, contents: false });
  expect([names(null), names("C:\\"), names("D:\\")]).toEqual([true, false, true]);
  expect(isIndexing(all, { within: "C:\\", contents: true })).toBe(true);
  expect(isIndexing({ ...all, paused: true }, { within: null, contents: true })).toBe(false);
});

test("what has not begun has no progress, and what is not connected does not count", () => {
  const half = at("C:\\", "rebuilding", { progress: 0.5 });
  const batch = ["C:\\", "D:\\"];
  expect(notice(null, [half, at("D:\\", "notIndexed")], {}, batch)).toMatchObject({
    progress: null,
  });
  expect(notice(null, [half, at("D:\\", "offline")], {}, batch)).toMatchObject({ progress: 0.5 });
  expect(notice(null, [{ ...half, progress: 0.29 }])).toMatchObject({ progress: 0.29 });
  expect(notice(null, [{ ...half, progress: 0.6299 }])).toMatchObject({ progress: 0.62 });
});

const tell = (locations: IndexedLocation[], more = {}) =>
  receive({ event: "search.indexStatusChanged", data: status(locations, more) });
const said = () => indexNotice(useIndex.getState(), null)?.kind;

test("each location is given a moment before it is said that it changes", () => {
  vi.useFakeTimers();
  followIndex();
  const slow = at("C:\\", "building", { progress: 0.2 });
  tell([slow, at("D:\\", "ready")]);
  const inside = () => indexNotice(useIndex.getState(), "D:\\");
  tell([slow, at("D:\\", "updating")]);
  vi.advanceTimersByTime(299);
  tell([{ ...slow, progress: 0.3 }, at("D:\\", "updating")]);
  expect(inside()).toBeNull();
  vi.advanceTimersByTime(1);
  expect(inside()).toEqual({ kind: "updating" });
  tell([slow, at("D:\\", "ready")]);
  expect(inside()).toBeNull();
});

test("what is ready before the others still counts in the progress", () => {
  const [c, d] = [at("C:\\", "rebuilding", { progress: 0.5 }), at("D:\\", "rebuilding")];
  tell([c, { ...d, progress: 0 }]);
  vi.advanceTimersByTime(300);
  tell([c, at("D:\\", "ready")]);
  expect(indexNotice(useIndex.getState(), null)).toEqual({ kind: "rebuilding", progress: 0.75 });
  tell([at("C:\\", "ready"), at("D:\\", "ready")]);
  expect(said()).toBeUndefined();
  // The next time starts anew.
  tell([c, at("D:\\", "ready")]);
  vi.advanceTimersByTime(300);
  expect(indexNotice(useIndex.getState(), null)).toEqual({ kind: "rebuilding", progress: 0.5 });
});

const [c, d] = ["C:\\", "D:\\"];
type States = [c: IndexState, d: IndexState];

/** How often it is said that the index is rebuilt, when the locations have these states. */
function rebuilt(paths: string[], [before, ...states]: States[], more = {}): number {
  const both = ([one, other]: States) => [at(c, one), at(d, other)];
  tell(both(before as States));
  let count = 0;
  const stop = useNotice.subscribe(() => {
    count += 1;
  });
  askRebuild(paths);
  void rebuild();
  for (const each of states) tell(both(each), more);
  stop();
  return count;
}

test("it is said once when what was meant is rebuilt, however fast", () => {
  const from: States = ["failed", "failed"];
  const ready: States = ["ready", "failed"];
  expect(rebuilt([c], [from, from, ["rebuilding", "failed"], ready])).toBe(1);
  expect(rebuilt([c], [from, ["building", "failed"], ready, ready])).toBe(1);
  expect(rebuilt([c], [from, ready])).toBe(1);
});

test("several locations can begin and end one after the other", () => {
  const states: States[] = [
    ["failed", "failed"],
    ["rebuilding", "failed"],
    ["ready", "failed"],
    ["ready", "rebuilding"],
  ];
  expect(rebuilt([c, d], states)).toBe(0);
  expect(rebuilt([c, d], [...states, ["ready", "ready"]])).toBe(1);
  expect(rebuilt([], [...states, ["ready", "ready"]])).toBe(1);
});

test("what is not connected does not count when everything is rebuilt", () => {
  const states: States[] = [
    ["ready", "offline"],
    ["rebuilding", "offline"],
    ["ready", "offline"],
  ];
  expect(rebuilt([], states)).toBe(1);
});

test("rebuilding can be paused before it is done", () => {
  const states: States[] = [
    ["failed", "ready"],
    ["rebuilding", "ready"],
    ["paused", "ready"],
  ];
  expect(rebuilt([c], states, { paused: true })).toBe(0);
  expect(rebuilt([c], [...states, ["rebuilding", "ready"], ["ready", "ready"]])).toBe(1);
});

test("nothing is said when the rebuilding fails, or the location is gone", () => {
  for (const end of ["failed", "offline"] as const) {
    const states: States[] = [
      ["failed", "ready"],
      ["rebuilding", "ready"],
      [end, "ready"],
    ];
    expect(rebuilt([c], [...states, ["ready", "ready"]])).toBe(0);
  }
  expect(
    rebuilt(
      [c],
      [
        ["failed", "ready"],
        ["rebuilding", "ready"],
      ],
    ),
  ).toBe(0);
  const said = vi.fn();
  const stop = useNotice.subscribe(said);
  tell([at(d, "ready")]);
  tell([at(c, "ready"), at(d, "ready")]);
  stop();
  expect(said).not.toHaveBeenCalled();
});

test("rebuilding again is said once", () => {
  tell([at(c, "failed")]);
  const said = vi.fn();
  const stop = useNotice.subscribe(said);
  for (let i = 0; i < 2; i++) {
    askRebuild([c]);
    void rebuild();
  }
  tell([at(c, "rebuilding")]);
  tell([at(c, "ready")]);
  stop();
  expect(said).toHaveBeenCalledTimes(1);
});

test("adding a folder keeps all other locations and what is left out", async () => {
  vi.useRealTimers();
  const others = [
    at("C:\\", "ready"),
    at("D:\\", "ready", { enabled: false }),
    at("C:\\Work", "ready", { partOf: "C:\\" }),
    at("E:\\Photos", "ready", { enabled: false }),
  ];
  const added = addToIndex("e:\\photos\\");
  const reply = { id: asked.at(-1)?.id, result: status(others, { excluded: ["C:\\Temp"] }) };
  receive(reply);
  await new Promise((resolve) => setTimeout(resolve));
  expect(asked.at(-1)).toMatchObject({
    method: "search.setLocations",
    params: {
      locations: [
        { path: "C:\\", enabled: true },
        { path: "D:\\", enabled: false },
        { path: "C:\\Work", enabled: true },
        { path: "e:\\photos\\", enabled: true },
      ],
      excluded: ["C:\\Temp"],
    },
  });
  receive({ id: asked.at(-1)?.id, result: {} });
  await added;
});
