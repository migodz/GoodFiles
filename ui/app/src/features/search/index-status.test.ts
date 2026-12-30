import type { IndexedLocation, IndexState, IndexStatus } from "@goodfiles/contracts";
import { expect, test } from "vitest";
import { indexNotice, isComplete } from "./index-status";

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

test("names are complete before contents are", () => {
  const ready = status([at("C:\\", "ready")], { pendingContents: 3 });
  expect([isComplete(ready, false), isComplete(ready, true)]).toEqual([true, false]);
  expect(isComplete(status([at("C:\\", "updating")]), false)).toBe(false);
});
