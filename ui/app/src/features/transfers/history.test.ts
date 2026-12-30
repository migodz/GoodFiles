import type { JournalEntry, JournalQuery } from "@goodfiles/contracts";
import { beforeEach, expect, test } from "vitest";
import { connect } from "../../core/bridge";
import { sampleStatus } from "../operations/sample";
import { receiveStatus, useTasks } from "../operations/tasks";
import { clearHistory, loadHistory, loadOlder, useHistory } from "./history";

const entry = (id: number): JournalEntry => ({
  id: String(id),
  atMs: id,
  operation: sampleStatus().operation,
  items: 1,
  skippedItems: 0,
  undone: false,
  canUndo: true,
  state: "done",
  verified: false,
  bytes: 1,
});

let all: JournalEntry[] = [];
let fails = false;

beforeEach(() => {
  all = Array.from({ length: 250 }, (_, i) => entry(250 - i));
  fails = false;
  useHistory.setState({ entries: [], loaded: false, more: false, error: null });
  connect({
    start: ({ message }) => {
      send = message;
    },
    send: ({ id, method, params }) => {
      if (fails) return send({ id, error: { code: "internal" } });
      if (method === "ops.clearTransfers") {
        all = [];
        return send({ id, result: {} });
      }
      const { before, limit, part } = params as JournalQuery;
      expect(part).toBe("transfers");
      const from = before === null ? 0 : all.findIndex((item) => item.id === before) + 1;
      send({ id, result: { entries: all.slice(from, from + limit) } });
    },
  });
});
let send: (data: unknown) => void = () => undefined;

const ids = () => useHistory.getState().entries.map(({ id }) => Number(id));

test("older records are read in parts, each one once", async () => {
  await loadHistory();
  expect(ids()).toHaveLength(100);
  await Promise.all([loadOlder(), loadOlder()]);
  expect(ids()).toHaveLength(200);
  await loadOlder();
  await loadOlder();
  expect(ids()).toEqual(all.map(({ id }) => Number(id)));
  expect(useHistory.getState().more).toBe(false);
});

test("a new record comes to the top and the older ones stay", async () => {
  await loadHistory();
  await loadOlder();
  all = [entry(251), ...all];
  await loadHistory();
  expect(ids()).toHaveLength(201);
  expect(ids()[0]).toBe(251);
  expect(new Set(ids()).size).toBe(201);
});

test("clearing removes the records and the operations that ended", async () => {
  useTasks.setState({ tasks: new Map() });
  receiveStatus(sampleStatus({ task: 1, state: "done" }));
  receiveStatus(sampleStatus({ task: 2 }));
  await loadHistory();
  await clearHistory();
  expect(ids()).toEqual([]);
  expect([...useTasks.getState().tasks.keys()]).toEqual([2]);
});

test("a failure is kept, and what was read before stays", async () => {
  await loadHistory();
  fails = true;
  await loadHistory();
  expect(useHistory.getState().error).toEqual({ code: "internal" });
  expect(ids()).toHaveLength(100);
});
