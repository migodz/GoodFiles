import type { RecentItem } from "@goodfiles/contracts";
import { afterEach, beforeEach, expect, test, vi } from "vitest";
import { TAKES_MS, testHost } from "../home/test-host";

beforeEach(() => void vi.useFakeTimers());
afterEach(() => void vi.useRealTimers());

const settled = () => vi.advanceTimersByTimeAsync(TAKES_MS * 20);
const files = (count: number): RecentItem[] =>
  Array.from({ length: count }, (_, index) => ({
    path: `D:\\${index}.txt`,
    folder: false,
    kind: "text",
    openedMs: Date.now() - index,
  }));

async function start({ keeps = true, count = 3 } = {}) {
  const state = { keeps, files: files(count) };
  const host = await testHost({
    "settings.get": () => ({ values: { "settings.keepRecent": state.keeps } }),
    "settings.set": ({ values }) => {
      state.keeps = values["settings.keepRecent"] !== false;
      host.emit("settings.changed", { values, reset: [] });
      return {};
    },
    "library.recent": ({ limit, folders }) => {
      const items = state.keeps && !folders ? state.files : [];
      return { items: items.slice(0, limit), total: items.length };
    },
  });
  const { loadSettings, setSetting } = await import("../../core/settings");
  const loading = loadSettings();
  await settled();
  await loading;
  const recent = { ...(await import("./store")), ...(await import("./state")) };
  return { host, state, recent, setSetting };
}

test("records are read once they are kept again, and are gone once they are not", async () => {
  const { recent, setSetting } = await start({ keeps: false });
  recent.enterRecent({ kind: "recent" });
  await settled();
  expect(recent.useRecent.getState()).toMatchObject({ keeps: false, files: [] });
  void setSetting("settings.keepRecent", true);
  await settled();
  expect(recent.useRecent.getState()).toMatchObject({ keeps: true, total: 3 });
  void setSetting("settings.keepRecent", false);
  await settled();
  expect(recent.useRecent.getState()).toMatchObject({ keeps: false, files: [], total: 0 });
});

test("the last of many files stays selected when another one comes", async () => {
  const { recent, state, host } = await start({ count: 300 });
  recent.enterRecent({ kind: "recent" });
  await settled();
  const last = "item:d:\\299.txt";
  recent.select(last);
  const seen = new Set<string>();
  recent.useRecent.subscribe(({ selection }) => {
    for (const key of selection) seen.add(key);
  });
  state.files = [{ ...files(1)[0], path: "D:\\new.txt" } as RecentItem, ...state.files];
  host.changed();
  await settled();
  expect(recent.useRecent.getState().total).toBe(301);
  expect([...seen]).toEqual([last]);
});

test("an answer that is older than another one does not replace it", async () => {
  const { recent, state, host } = await start();
  recent.enterRecent({ kind: "recent" });
  await settled();
  host.answersAfter(TAKES_MS * 5);
  state.files = files(1);
  host.changed();
  await vi.advanceTimersByTimeAsync(TAKES_MS * 0.7);
  host.answersAfter(TAKES_MS);
  state.files = files(2);
  host.changed();
  await settled();
  expect(recent.useRecent.getState().files).toHaveLength(2);
});

test("a list that is not on screen is only read when someone comes back", async () => {
  const { recent, state, host } = await start();
  const place = { kind: "recent" } as const;
  recent.enterRecent(place);
  await settled();
  recent.leaveRecent(place, 0);
  const before = host.sent("library.recent").length;
  state.files = files(5);
  host.changed();
  host.changed();
  await settled();
  expect(host.sent("library.recent")).toHaveLength(before);
  recent.enterRecent(place);
  await settled();
  // Files and folders, once each.
  expect(host.sent("library.recent")).toHaveLength(before + 2);
  expect(recent.useRecent.getState().total).toBe(5);
});
