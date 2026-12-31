import type { Operation, RecycledItem, RecycledQuery } from "@goodfiles/contracts";
import { beforeEach, expect, test, vi } from "vitest";
import { connect } from "../../core/bridge";
import { sampleFailures, sampleStatus } from "../operations/sample";
import { followTasks, useTasks } from "../operations/tasks";
import { restore } from "./restore";
import { selectedOf, usageOf, useBin } from "./state";
import { chooseDrive, followBin, nearlyFull, select, sortBy } from "./store";

// Nothing has the keyboard.
vi.stubGlobal("document", { activeElement: null });

const item = (number: number): RecycledItem => ({
  id: `${number < 300 ? "C" : "D"}:\\$R${number}`,
  name: `${number}.txt`,
  originalPath: `C:\\Work\\${number}.txt`,
  kind: "text",
  size: 1,
  deletedMs: number,
  originalFolderExists: true,
  nameTaken: false,
});
const bin = (drive: string, items: number) => ({
  drive,
  enabled: true,
  items,
  bytes: items * 10,
  capacity: 5000,
});

let all: RecycledItem[] = [];
let queries: RecycledQuery[] = [];
let fails = false;
let answers: (() => void)[] | null = null;
let started: Operation[] = [];
let send: (data: unknown) => void = () => undefined;
let stop: () => void = () => undefined;

beforeEach(async () => {
  stop();
  all = Array.from({ length: 450 }, (_, number) => item(number));
  queries = [];
  started = [];
  fails = false;
  answers = null;
  useTasks.setState({ tasks: new Map() });
  connect({
    start: ({ message }) => {
      send = message;
    },
    send: ({ id, method, params }) => {
      if (method === "ops.recycled") {
        const query = params as RecycledQuery;
        queries.push(query);
        const { scope } = query;
        const shown = all.filter((each) => scope.kind === "all" || each.id[0] === scope.drive[0]);
        const from = query.after === null ? 0 : Number(query.after);
        const to = from + query.limit;
        const next = to < shown.length ? String(to) : null;
        return send({ id, result: { items: shown.slice(from, to), next } });
      }
      if (method === "ops.recycleBins") {
        const own = all.length;
        const answer = () =>
          send({ id, result: { bins: [bin("C:\\", own - 150), bin("D:\\", 150)] } });
        return answers ? answers.push(answer) : answer();
      }
      if (method === "ops.start") {
        const { operation } = params as { operation: Operation };
        started.push(operation);
        send({ id, result: { task: 1 } });
        const failed = sampleFailures(["accessDenied", "C:\\Work\\1.txt"]);
        const end = fails ? failed : { state: "done" as const };
        return send({ event: "ops.statusChanged", data: sampleStatus({ task: 1, ...end }) });
      }
      send({ id, result: { items: [] } });
    },
  });
  await followTasks();
  stop = followBin();
  await vi.waitFor(() => expect(useBin.getState().complete).toBe(true));
});
const names = () => useBin.getState().items.map(({ name }) => Number.parseInt(name, 10));

test("all parts are read, one after the other", () => {
  expect(names()).toEqual(all.map((_, i) => i));
  expect(queries.map(({ after }) => after)).toEqual([null, "200", "400"]);
});

test("a single drive is asked for by its own name, and only that is shown", async () => {
  chooseDrive("D:\\");
  await vi.waitFor(() => expect(names()).toHaveLength(150));
  expect(queries.at(-1)?.scope).toEqual({ kind: "drive", drive: "D:\\" });
  expect(usageOf(useBin.getState())).toEqual({ items: 150, bytes: 1500 });
});

test("a range goes from where it began, and one item can be added or taken away", () => {
  select(5, "only");
  select(8, "range");
  select(3, "range");
  expect(selectedOf(useBin.getState()).map(({ name }) => name)).toEqual([
    "3.txt",
    "4.txt",
    "5.txt",
  ]);
  select(4, "toggle");
  select(9, "toggle");
  expect(selectedOf(useBin.getState()).map(({ name }) => name)).toEqual([
    "3.txt",
    "5.txt",
    "9.txt",
  ]);
});

test("the selection and the keyboard stay with their items when others go", async () => {
  select(7, "only");
  all = all.slice(3);
  send({ event: "ops.recycleBinChanged", data: { drives: ["C:\\"] } });
  await vi.waitFor(() => expect(names()).toHaveLength(447));
  const state = useBin.getState();
  expect(selectedOf(state).map(({ name }) => name)).toEqual(["7.txt"]);
  expect(state.current).toBe(4);
});

test("as many selected as were read are not taken for the same items", () => {
  const ids = [item(1), item(2), item(3)];
  expect(
    selectedOf({
      items: ids.slice(0, 2),
      selection: new Set([ids[1]?.id ?? "", ids[2]?.id ?? ""]),
    }),
  ).toEqual([ids[1]]);
});

test("changes on another drive do not read the list again", async () => {
  chooseDrive("D:\\");
  await vi.waitFor(() => expect(names()).toHaveLength(150));
  const before = queries.length;
  send({ event: "ops.recycleBinChanged", data: { drives: ["C:\\"] } });
  await Promise.resolve();
  expect(queries).toHaveLength(before);
});

test("restored items leave at once, and come back when that fails", async () => {
  const id = all[1]?.id ?? "";
  fails = true;
  const done = restore([id]);
  expect(names()).not.toContain(1);
  await done;
  expect(started).toEqual([{ kind: "restore", items: [id], target: null }]);
  expect(names()).toContain(1);
});

test("the same column turns the order, another one begins with its own", async () => {
  sortBy("deleted");
  expect(useBin.getState().descending).toBe(false);
  sortBy("name");
  expect(useBin.getState()).toMatchObject({ sort: "name", descending: false });
  sortBy("size");
  expect(useBin.getState().descending).toBe(true);
});

test("a bin is nearly full with less than a tenth left", () => {
  expect(nearlyFull({ ...bin("C:\\", 0), bytes: 4600 })).toBe(true);
  expect(nearlyFull({ ...bin("C:\\", 0), bytes: 4500 })).toBe(false);
  expect(nearlyFull({ ...bin("C:\\", 0), bytes: 4600, capacity: null })).toBe(false);
});

test("an earlier answer about the totals does not replace a later one", async () => {
  answers = [];
  send({ event: "ops.recycleBinChanged", data: { drives: ["C:\\"] } });
  all = all.slice(10);
  send({ event: "ops.recycleBinChanged", data: { drives: ["C:\\"] } });
  await vi.waitFor(() => expect(answers).toHaveLength(2));
  for (const answer of [...(answers ?? [])].reverse()) answer();
  await vi.waitFor(() => expect(usageOf(useBin.getState()).items).toBe(440));
  await Promise.resolve();
  expect(usageOf(useBin.getState()).items).toBe(440);
});
