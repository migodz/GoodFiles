import type { CheckRename, ErrorInfo } from "@goodfiles/contracts";
import { beforeEach, expect, test, vi } from "vitest";
import { connect } from "../../core/bridge";
import { followNames } from "./check";
import type { RuleSpec } from "./rules";
import { actionsOf, createSession, type RenameItem } from "./session";

const item = (name: string): RenameItem => ({
  item: { kind: "path", path: `D:\\Work\\${name}` },
  path: `D:\\Work\\${name}`,
  name,
  kind: "text",
  modifiedMs: 0,
});
const replace = (find: string, replacement: string): RuleSpec => ({
  kind: "replace",
  find,
  replacement,
});

/** Answers are given by hand, to be late. */
interface Asked {
  names: string[];
  answer: (problems: (ErrorInfo | null)[]) => void;
  fail: () => void;
}
let asked: Asked[] = [];
const failed = vi.fn();

beforeEach(() => {
  asked = [];
  failed.mockReset();
  let send: (data: unknown) => void = () => undefined;
  connect({
    start: ({ message }) => {
      send = message;
    },
    send: ({ id, params }) => {
      const names = (params as CheckRename).changes.map(({ newName }) => newName);
      asked.push({
        names,
        answer: (problems) => send({ id, result: { problems } }),
        fail: () => send({ id, error: { code: "internal" } }),
      });
    },
  });
});
const request = async (number: number) => {
  await vi.waitFor(() => expect(asked).toHaveLength(number));
  return asked[number - 1] ?? expect.fail();
};

test("only names that change are asked about, and only those are counted", async () => {
  const session = createSession(
    [item("a.txt"), item("b.txt"), item("a2.txt")],
    [replace("a", "c")],
  );
  actionsOf(session).toggle(2);
  followNames(session, failed);
  const { names, answer } = await request(1);
  expect(names).toEqual(["c.txt"]);
  answer([{ code: "alreadyExists" }]);
  await vi.waitFor(() => expect(session.getState().changes).toBe(1));
  expect([...session.getState().marks]).toEqual([[0, "taken"]]);
});

test("while the host answers, later names wait, and only the last ones are checked", async () => {
  const session = createSession([item("a.txt")], [replace("a", "b")]);
  const { change } = actionsOf(session);
  const id = session.getState().rules[0]?.id ?? 0;
  followNames(session, failed);
  const first = await request(1);
  change(id, replace("a", "c"));
  change(id, replace("a", "d"));
  expect(asked).toHaveLength(1);
  first.answer([{ code: "alreadyExists" }]);
  const second = await request(2);
  expect(second.names).toEqual(["d.txt"]);
  // The old answer is about another name.
  expect(session.getState().marks.size).toBe(0);
  second.answer([null]);
  await vi.waitFor(() => expect(session.getState().changes).toBe(1));
});

test("a name that Windows refuses keeps its exact reason", async () => {
  const session = createSession([item("a.txt")], [replace("a", "a:b")]);
  followNames(session, failed);
  (await request(1)).answer([{ code: "invalidName" }]);
  await vi.waitFor(() => expect(session.getState().marks.get(0)).toBe("characters"));
});

test("before applying, the host is asked again, and what is gone is told", async () => {
  const session = createSession([item("a.txt"), item("ab.txt")], [replace("a", "c")]);
  const check = followNames(session, failed);
  (await request(1)).answer([null, null]);
  await vi.waitFor(() => expect(session.getState().changes).toBe(2));
  const again = check.again();
  (await request(2)).answer([{ code: "notFound" }, null]);
  const result = await again;
  expect([...(result?.gone ?? [])]).toEqual([0]);
  actionsOf(session).leaveOut(result?.gone ?? new Set());
  const { items, gone } = session.getState();
  expect([items.length, gone]).toEqual([1, 1]);
  expect((await request(3)).names).toEqual(["cb.txt"]);
});

test("a failed check is told, and the next change is checked", async () => {
  const session = createSession([item("a.txt")], [replace("a", "b")]);
  const { change } = actionsOf(session);
  followNames(session, failed);
  (await request(1)).fail();
  await vi.waitFor(() => expect(failed).toHaveBeenCalledOnce());
  change(session.getState().rules[0]?.id ?? 0, replace("a", "c"));
  (await request(2)).answer([null]);
  await vi.waitFor(() => expect(session.getState().changes).toBe(1));
});
