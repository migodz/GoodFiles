import type { ViewSpec } from "@goodfiles/contracts";
import { encodeEntries, encodeOrder } from "@goodfiles/contracts/testing";
import { afterEach, beforeEach, describe, expect, test, vi } from "vitest";
import { connect } from "../../core/bridge";
import { activeTab, navigate, placeOf } from "../../core/navigation";
import {
  chosePosition,
  closeFolder,
  leaveFolder,
  openFolder,
  openParent,
  refresh,
  select,
  setup,
  sortBy,
  useFolder,
} from "./store";

interface Request {
  id: number;
  method: string;
  params: { path?: string; view?: ViewSpec };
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
