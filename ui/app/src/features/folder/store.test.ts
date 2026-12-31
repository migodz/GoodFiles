import type { ViewSpec } from "@goodfiles/contracts";
import { encodeEntries, encodeOrder } from "@goodfiles/contracts/testing";
import { afterEach, beforeEach, describe, expect, test, vi } from "vitest";
import { connect } from "../../core/bridge";
import { installFeatures } from "../../core/feature";
import { activeTab, navigate, placeOf } from "../../core/navigation";
import { useSelection } from "../../core/selection";
import {
  chosePosition,
  clearSelection,
  closeFolder,
  leaveFolder,
  openFolder,
  openParent,
  openRow,
  refresh,
  select,
  setup,
  sortBy,
  stopReading,
  useFolder,
} from "./store";

interface Request {
  id: number;
  method: string;
  params: { path?: string; view?: ViewSpec; items?: unknown; paths?: unknown };
}

/** The host: keeps what was asked, and answers when a test says so. */
let asked: Request[] = [];
let receive: { message(data: unknown): void; frame(bytes: ArrayBuffer): void };
let lastListing = 0;

const get = useFolder.getState;
const sent = (method: string) => asked.filter((request) => request.method === method);
const settle = () => vi.advanceTimersByTimeAsync(0);
const place = (path: string) => ({ kind: "folder" as const, path });

async function answer(request: Request | undefined, result: unknown = {}): Promise<void> {
  if (!request) throw new Error("Nothing was asked");
  receive.message({ id: request.id, result });
  await settle();
}

async function fail(request: Request | undefined, code = "offline"): Promise<void> {
  if (!request) throw new Error("Nothing was asked");
  receive.message({ id: request.id, error: { code } });
  await settle();
}

const progress = (listing: number, code: string | null, complete = false) =>
  receive.message({
    event: "browse.progress",
    data: { listing, complete, error: code === null ? null : { code } },
  });

function order(listing: number, revision: number, names: string[], complete = true): void {
  const entries = names.map((name) => ({ name, kind: "text" as const }));
  receive.frame(encodeEntries(listing, revision, 0, entries));
  const rows = Uint32Array.from(names, (_, i) => i);
  receive.frame(encodeOrder(listing, revision, names.length, rows, complete));
}

/** Answers the request to open a folder. */
async function arrive(path: string, names = ["a", "b", "c", "d"], complete = true) {
  const listing = ++lastListing;
  order(listing, 1, names, complete);
  const request = sent("browse.open").findLast((open) => open.params.path === path);
  await answer(request, { listing, path, breadcrumbs: [], capabilities: {} });
  return listing;
}

const listeners = new Map<string, () => void>();
vi.stubGlobal("addEventListener", (type: string, listener: () => void) => {
  listeners.set(type, listener);
});
vi.stubGlobal("requestAnimationFrame", () => 0);
connect({
  send: (message) => asked.push(message as Request),
  start: (to) => {
    receive = to;
  },
});
setup();

beforeEach(() => {
  vi.useFakeTimers();
});

afterEach(() => {
  closeFolder();
  vi.useRealTimers();
  asked = [];
});

test("a slow folder that was replaced does not come back", async () => {
  void openFolder(place("D:"));
  await vi.advanceTimersByTimeAsync(100);
  void openFolder(place("E:"));
  await arrive("E:");
  await vi.advanceTimersByTimeAsync(1000);
  expect(get()).toMatchObject({ path: "E:", loading: false });
  expect(get().listing?.rows).toBe(4);

  void openFolder(place("D:"));
  closeFolder();
  await vi.advanceTimersByTimeAsync(1000);
  expect(get()).toMatchObject({ path: null, loading: false });
});

test("sorting while a folder is being opened applies to that folder", async () => {
  void openFolder(place("D:"));
  await arrive("D:");
  void openFolder(place("E:"));
  void sortBy("size");
  await answer(sent("browse.setView")[0]);
  const listing = await arrive("E:");
  expect(sent("browse.setView").at(-1)?.params).toEqual({ listing, view: get().view });
  expect(get().view).toMatchObject({ sort: "size", descending: true });
});

test("holding the refresh key reads the folder once more at most", async () => {
  void openFolder(place("D:"));
  await arrive("D:");
  for (let i = 0; i < 90; i++) void refresh();
  expect(sent("browse.refresh")).toHaveLength(1);
  await answer(sent("browse.refresh")[0]);
  expect(sent("browse.refresh")).toHaveLength(2);
  await answer(sent("browse.refresh")[1]);
  expect(sent("browse.refresh")).toHaveLength(2);
  void refresh();
  expect(sent("browse.refresh")).toHaveLength(3);
  await answer(sent("browse.refresh")[2]);
});

test("coming back restores the selection when the items arrive in parts", async () => {
  const work = place("D:");
  const names = ["a", "b", "c", "d"];
  void openFolder(work);
  await arrive("D:", names);
  select(0);
  select(3, "toggle");
  leaveFolder(work, 70);
  void openFolder(place("E:"));
  await arrive("E:");
  expect(get().selection.size).toBe(0);

  void openFolder(work);
  const listing = await arrive("D:", names.slice(0, 2), false);
  // Leaving at once keeps what was remembered.
  leaveFolder(work, 0);
  order(listing, 2, names);
  expect([...get().selection.in(Uint32Array.of(0, 1, 2, 3))]).toEqual([0, 3]);
  expect(get()).toMatchObject({ current: 3, reveal: { top: 70 } });
});

describe("while the rest of a folder arrives that was seen before", () => {
  const work = place("D:");
  const names = ["a", "b", "c", "d"];
  const chosen = () => [...get().selection.in(Uint32Array.of(0, 1, 2, 3))];
  let listing: number;

  beforeEach(async () => {
    void openFolder(work);
    await arrive("D:", names);
    select(0);
    select(3, "toggle");
    leaveFolder(work, 70);
    void openFolder(work);
    listing = await arrive("D:", names.slice(0, 2), false);
  });

  test("scrolling keeps the position and restores the selection", () => {
    const { reveal } = get();
    chosePosition();
    order(listing, 2, names);
    expect(chosen()).toEqual([0, 3]);
    expect(get().reveal).toBe(reveal);
  });

  test("a press does not count as scrolling", () => {
    const { reveal } = get();
    listeners.get("pointerdown")?.();
    order(listing, 2, names);
    expect(get().reveal).not.toBe(reveal);
    expect(get().reveal).toEqual({ top: 70 });
  });

  test("the position is reached as soon as there are enough rows", () => {
    const { reveal } = get();
    order(listing, 2, names.slice(0, 3), false);
    expect(get().reveal).not.toBe(reveal);
    expect(get().reveal).toEqual({ top: 70 });
  });

  test("whoever scrolled is not taken back by any of the parts", () => {
    const { reveal } = get();
    chosePosition();
    order(listing, 2, names.slice(0, 3), false);
    order(listing, 3, names);
    expect(get().reveal).toBe(reveal);
  });

  test("moving with the keyboard chooses the position", () => {
    select(0, "only", true);
    const { reveal } = get();
    order(listing, 2, names);
    expect(get().reveal).toBe(reveal);
    expect(chosen()).toEqual([0]);
  });

  test("letting go of the selection keeps the way back to the position", async () => {
    clearSelection();
    order(listing, 2, names);
    expect(get().reveal).toEqual({ top: 70 });
    expect(chosen()).toEqual([]);

    leaveFolder(work, 70);
    void openFolder(work);
    await arrive("D:", names.slice(0, 2), false);
    clearSelection();
    leaveFolder(work, 0);
    void openFolder(work);
    await arrive("D:", names);
    expect(get().reveal).toEqual({ top: 70 });
    expect(chosen()).toEqual([]);
  });

  test("another order leaves the old position behind", async () => {
    void sortBy("size");
    await answer(sent("browse.setView").at(-1));
    const { reveal } = get();
    order(listing, 2, names);
    expect(get().reveal).toBe(reveal);
    expect(chosen()).toEqual([0, 3]);
  });

  test("another order also counts while the folder is still being opened", async () => {
    void openFolder(work);
    void sortBy("size");
    await answer(sent("browse.setView").at(-1));
    listing = await arrive("D:", names.slice(0, 2), false);
    await answer(sent("browse.setView").at(-1));
    const { reveal } = get();
    order(listing, 2, names);
    expect(get().reveal).toBe(reveal);
  });

  test("scrolling in one folder does not count for the next", async () => {
    chosePosition();
    void openFolder(place("E:"));
    await arrive("E:");
    void openFolder(work);
    listing = await arrive("D:", names.slice(0, 2), false);
    const { reveal } = get();
    order(listing, 2, names);
    expect(get().reveal).not.toBe(reveal);
    expect(get().reveal).toEqual({ top: 70 });
  });

  test("leaving again remembers where the reader went, and the whole selection", async () => {
    chosePosition();
    leaveFolder(work, 30);
    void openFolder(work);
    await arrive("D:", names);
    expect(chosen()).toEqual([0, 3]);
    expect(get().reveal).toEqual({ top: 30 });
  });
});

test("answers that come after another folder was chosen change nothing", async () => {
  void openFolder(place("D:"));
  void openFolder(place("E:"));
  const shown = await arrive("E:");
  const late = await arrive("D:", ["late"]);
  expect(get()).toMatchObject({ path: "E:", listing: { id: shown }, error: null });
  expect(sent("browse.close").map(({ params }) => params)).toContainEqual({ listing: late });

  void openFolder(place("F:"));
  void openFolder(place("G:"));
  await arrive("G:");
  await fail(sent("browse.open").find(({ params }) => params.path === "F:"));
  expect(get()).toMatchObject({ path: "G:", error: null });

  void refresh();
  void openFolder(place("H:"));
  await arrive("H:");
  await fail(sent("browse.refresh")[0]);
  expect(get()).toMatchObject({ path: "H:", error: null });
});

test("a folder stays on screen while it is sorted, however long that takes", async () => {
  void openFolder(place("D:"));
  await arrive("D:");
  const { view } = get();
  void openFolder(place("E:"));
  await vi.advanceTimersByTimeAsync(250);
  void sortBy("size");
  const listing = await arrive("E:");
  await vi.advanceTimersByTimeAsync(1000);
  expect(get()).toMatchObject({ loading: false, listing: { id: listing, rows: 4 } });
  // It is here, so an order that fails is no reason to take it away.
  await fail(sent("browse.setView").at(-1));
  expect(get()).toMatchObject({ error: null, listing: { id: listing } });
  expect(get().view).toBe(view);
});

test("an order that fails returns to the one before", async () => {
  void openFolder(place("D:"));
  await arrive("D:");
  const before = get().view;
  const sorted = expect(sortBy("size")).rejects.toThrow();
  expect(get().view.sort).toBe("size");
  await fail(sent("browse.setView")[0]);
  await sorted;
  expect(get().view).toBe(before);
});

test("an error while reading is shown whenever it comes, until the folder is read again", async () => {
  void openFolder(place("D:"));
  progress(lastListing + 1, "offline");
  const listing = await arrive("D:", ["a"], false);
  expect(get().error).toEqual({ code: "offline" });
  void refresh();
  order(listing, 2, ["a", "b"]);
  await answer(sent("browse.refresh")[0]);
  expect(get()).toMatchObject({ error: null, listing: { rows: 2 } });
  progress(listing, "accessDenied");
  expect(get().error).toEqual({ code: "accessDenied" });
  // The host went on by itself, and has everything now.
  progress(listing, null);
  expect(get().error).toEqual({ code: "accessDenied" });
  progress(listing, null, true);
  expect(get().error).toBeNull();
});

test("an error that was over before the folder is on screen is not shown", async () => {
  void openFolder(place("D:"));
  progress(lastListing + 1, "offline");
  progress(lastListing + 1, null, true);
  await arrive("D:");
  expect(get().error).toBeNull();
});

test("going up twice goes up twice, also while the first folder is being read", async () => {
  navigate.to(place("D:\\A\\B\\C"));
  void openFolder(place("D:\\A\\B\\C"));
  await arrive("D:\\A\\B\\C");
  openParent();
  openParent();
  expect(placeOf(activeTab())).toMatchObject({ path: "D:\\A" });
});

test("trying again in vain keeps what was read", async () => {
  void openFolder(place("D:"));
  const listing = await arrive("D:", ["a", "b"], false);
  progress(listing, "offline");
  void refresh();
  await fail(sent("browse.refresh")[0], "offline");
  expect(get()).toMatchObject({ error: { code: "offline" }, listing: { rows: 2 } });

  // Nothing of it is there any more.
  void refresh();
  await fail(sent("browse.refresh")[1], "notFound");
  expect(get()).toMatchObject({ error: { code: "notFound" }, listing: null });
});

test("after stopping, the folder can be read again at once", async () => {
  void openFolder(place("D:"));
  const listing = await arrive("D:", ["a", "b"], false);
  progress(listing, "offline");
  void refresh();
  void stopReading();
  progress(listing, "cancelled");
  void refresh();
  expect(sent("browse.refresh")).toHaveLength(2);
  expect(get().error).toBeNull();
  await fail(sent("browse.refresh")[0], "cancelled");
  expect(get()).toMatchObject({ error: null, listing: { rows: 2 } });
  await fail(sent("browse.refresh")[1], "cancelled");
  expect(get()).toMatchObject({ error: { code: "cancelled" }, listing: { rows: 2 } });
});

test("a folder that does not answer can be stopped", async () => {
  void openFolder(place("D:"));
  await vi.advanceTimersByTimeAsync(400);
  expect(get().loading).toBe(true);
  await stopReading();
  expect(get()).toMatchObject({ path: "D:", loading: false, error: { code: "cancelled" } });
  await arrive("D:");
  expect(get()).toMatchObject({ listing: null, error: { code: "cancelled" } });
  void refresh();
  await arrive("D:");
  expect(get()).toMatchObject({ error: null, listing: { rows: 4 } });
});

test("a report without news draws nothing", async () => {
  void openFolder(place("D:"));
  const listing = await arrive("D:", ["a"], false);
  const before = get();
  progress(listing, null);
  expect(get()).toBe(before);
});

test("other features learn what is selected, in the order on screen", async () => {
  void openFolder(place("D:\\A"));
  const listing = await arrive("D:\\A");
  select(2);
  select(0, "toggle");
  const { folder, count, entries, refs } = useSelection.getState();
  expect({ folder, count }).toEqual({ folder: "D:\\A", count: 2 });
  expect(entries().map(({ name }) => name)).toEqual(["a", "c"]);
  expect(entries(1).map(({ name }) => name)).toEqual(["a"]);
  expect(refs()).toEqual([
    { kind: "entry", listing, entry: 0 },
    { kind: "entry", listing, entry: 2 },
  ]);
  closeFolder();
  expect(useSelection.getState()).toMatchObject({ folder: null, count: 0 });
  expect(useSelection.getState().entries()).toEqual([]);
});

test("a position does not return in another view, but the current item does", async () => {
  const first = place("D:\\A");
  void openFolder(first);
  await arrive("D:\\A");
  select(3);
  leaveFolder(first, 500);
  void openFolder(place("D:\\B"));
  await arrive("D:\\B");
  useFolder.setState({ views: new Map([["D:\\A", "sample.tiles"]]) });
  void openFolder(first);
  await arrive("D:\\A");
  expect(get().reveal).toEqual({ row: 3 });
  useFolder.setState({ views: new Map() });
});

test("a file opens in its application, and is remembered", async () => {
  openFolder(place("C:\\files"));
  await arrive("C:\\files");
  const before = sent("shell.open").length;
  openRow(1);
  expect(sent("shell.open")).toHaveLength(before + 1);
  const path = "C:\\files\\b";
  expect(sent("shell.open").at(-1)?.params.items).toEqual([{ kind: "path", path }]);
  await answer(sent("shell.open").at(-1));
  expect(sent("library.recordOpened").at(-1)?.params.paths).toEqual([path]);
});

test("a feature can open the files that it knows", async () => {
  const taken: string[] = [];
  installFeatures([
    { id: "other", openFile: ({ name }) => name === "c" },
    { id: "viewer", openFile: ({ name, path }) => name === "b" && taken.push(path) > 0 },
  ]);
  openFolder(place("C:\\pictures"));
  await arrive("C:\\pictures");
  const before = sent("shell.open").length;
  openRow(1);
  expect(taken).toEqual(["C:\\pictures\\b"]);
  expect(sent("shell.open")).toHaveLength(before);
  openRow(0);
  expect(sent("shell.open")).toHaveLength(before + 1);
  installFeatures([]);
});
