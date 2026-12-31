import type { McpApproval } from "@goodfiles/contracts";
import { expect, test } from "vitest";
import {
  answered,
  answering,
  arrived,
  caughtUp,
  closed,
  empty,
  nextOf,
  opened,
  postponed,
  type Requests,
  wanted,
} from "./queue";

const approval = (id: string, app = id): McpApproval => ({
  id,
  client: {
    id: app,
    name: app,
    kind: "other",
    program: null,
    access: "readOnly",
    folders: [],
    lastUsedMs: null,
  },
  plan: null,
  expiresMs: 0,
});
const [a, b, c] = [approval("a"), approval("b"), approval("c")];
const holding = (...approvals: McpApproval[]) => approvals.reduce(arrived, empty);
const order = ({ waiting }: Requests) => waiting.map(({ id }) => id);

test("the oldest one is shown, and the others follow", () => {
  let state = holding(a, b, c);
  expect(nextOf(state)?.id).toBe("a");
  [state] = closed(state, { id: "a", reason: "expired" });
  expect(nextOf(state)?.id).toBe("b");
  // The host tells every window, and may tell this one what it has read already.
  expect(order(arrived(state, b))).toEqual(["b", "c"]);
});

test("what was read joins what arrived while it was read", () => {
  // `b` arrived and is in the answer as well; `c` ended after the answer was made.
  expect(order(caughtUp(holding(b), [a, b, c], new Set(["c"])))).toEqual(["a", "b"]);
  // One that arrived after the answer was made is the newest.
  expect(order(caughtUp(holding(b), [a], new Set()))).toEqual(["a", "b"]);
  // The order that Esc has made stays.
  expect(order(caughtUp(postponed(opened(holding(a, b), "a"), "a"), [a, b], new Set()))).toEqual([
    "b",
    "a",
  ]);
});

test("one that was closed without an answer goes to the end", () => {
  let state = opened(holding(a, b, c), "a");
  expect(nextOf(state)).toBeUndefined();
  state = postponed(state, "a");
  expect(order(state)).toEqual(["b", "c", "a"]);
  expect(nextOf(state)?.id).toBe("b");
  // The only one is offered again.
  expect(nextOf(postponed(opened(holding(a), "a"), "a"))?.id).toBe("a");
});

test("while its dialog is on the way, no other is offered", () => {
  const state = wanted(holding(a, b), "b");
  expect(nextOf(state)).toBeUndefined();
  expect(opened(state, "b")).toMatchObject({ shown: "b", wanted: null });
});

test("a request that ends takes its dialog with it, and says why", () => {
  const open = opened(holding(a, b), "a");
  for (const [reason, tells] of [
    ["expired", "expired"],
    ["withdrawn", "withdrawn"],
    ["answered", null],
  ] as const) {
    const [state, told] = closed(open, { id: "a", reason });
    expect(state).toMatchObject({ shown: null });
    expect(order(state)).toEqual(["b"]);
    expect(told, reason).toBe(tells);
    // The user has asked for it, so they learn what became of it.
    expect(closed(wanted(holding(a), "a"), { id: "a", reason })[1]).toBe(tells);
    // Nobody was looking.
    expect(closed(holding(a), { id: "a", reason })[1]).toBeNull();
    expect(closed(open, { id: "b", reason })).toEqual([{ ...open, waiting: [a] }, null]);
  }
  expect(closed(open, { id: "unknown", reason: "expired" })).toEqual([open, null]);
});

test("the window that answers goes by the answer, not by what it hears", () => {
  const asked = answering(opened(holding(a, b), "a"), "a");
  // The host tells everyone before it answers.
  const [heard, told] = closed(asked, { id: "a", reason: "withdrawn" });
  expect(told).toBeNull();
  expect(heard.shown).toBe("a");
  const [state, outcome] = answered(heard, "a", { code: "changed" });
  expect(outcome).toBe("changed");
  expect(state).toMatchObject({ shown: null, answering: {} });
  expect(order(state)).toEqual(["b"]);
  // The other way round it is no news either.
  expect(closed(state, { id: "a", reason: "withdrawn" })).toEqual([state, null]);
});

test("what became of an answer", () => {
  const asked = answering(opened(holding(a), "a"), "a");
  const [heard] = closed(asked, { id: "a", reason: "answered" });
  expect(answered(asked, "a", null)).toEqual([empty, null]);
  expect(answered(asked, "a", { code: "notFound" })).toEqual([empty, "unavailable"]);
  // It is still open, so the user can try again.
  expect(answered(asked, "a", { code: "internal" })).toEqual([
    { ...opened(holding(a), "a"), answering: {} },
    "failed",
  ]);
  // The host was done with the request, but not with what it asked for.
  expect(answered(heard, "a", { code: "diskFull" })).toEqual([empty, "failed"]);
  // A folder that is gone does not end the request; its path tells the difference.
  const [missing, why] = answered(asked, "a", { code: "notFound", path: "D:\\gone" });
  expect(why).toBe("failed");
  expect(missing.shown).toBe("a");
});

test("one that is being answered is not offered again", () => {
  const state = postponed(answering(opened(holding(a, b), "a"), "a"), "a");
  expect(nextOf(state)?.id).toBe("b");
  expect(nextOf(postponed(answering(opened(holding(a), "a"), "a"), "a"))).toBeUndefined();
});
