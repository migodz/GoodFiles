import type { ViewSpec } from "@goodfiles/contracts";
import { encodeEntries, encodeOrder } from "@goodfiles/contracts/testing";
import { afterEach, beforeEach, expect, test, vi } from "vitest";
import { connect } from "../../core/bridge";
import {
  closeFolder,
  leaveFolder,
  openFolder,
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

vi.stubGlobal("addEventListener", () => undefined);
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
