import type { McpApproval, McpClosing, McpDecision } from "@goodfiles/contracts";
import { beforeEach, expect, test, vi } from "vitest";
import { connect, type Transport } from "../../core/bridge";
import { useNotices } from "../../core/notice";
import { empty, nextOf } from "./queue";
import { answer, followRequests, openRequest, openWanted, postpone, useRequests } from "./requests";

// It is read when a request arrives, and needs a window. The browser tests have the real one.
vi.mock("./request-dialog", () => ({ RequestDialog: () => null }));

const approval = (id: string): McpApproval => ({
  id,
  client: {
    id: "app",
    name: "App",
    kind: "other",
    program: null,
    access: "readOnly",
    folders: [],
    lastUsedMs: null,
  },
  plan: null,
  expiresMs: 0,
});

let requests: { id: number; method: string; params?: unknown }[];
let host: Parameters<Transport["start"]>[0];
const settled = () => new Promise((resolve) => setTimeout(resolve));
const asks = (id: string) => host.message({ event: "mcp.approvalRequested", data: approval(id) });
const ends = (id: string, reason: McpClosing) =>
  host.message({ event: "mcp.approvalClosed", data: { id, reason } });
const replies = (reply: object, method = requests.at(-1)?.method) =>
  host.message({ id: requests.findLast((each) => each.method === method)?.id, ...reply });
const order = () => useRequests.getState().waiting.map(({ id }) => id);
const told = () => useNotices.getState().notices.map(({ text }) => text);
/** As the window does when no other dialog is open. */
const open = async (id: string) => {
  await openRequest(id);
  openWanted();
};

let stop: () => void;
beforeEach(() => {
  stop?.();
  requests = [];
  connect({
    start: (to) => {
      host = to;
    },
    send: (request) => requests.push(request),
  });
  useRequests.setState(empty);
  useNotices.setState({ notices: [] });
  stop = followRequests();
});

test("a new window reads what is waiting, and does not bring back what has ended", async () => {
  expect(requests.map(({ method }) => method)).toEqual(["mcp.approvals"]);
  asks("c");
  ends("a", "expired");
  replies({ result: { approvals: ["a", "b", "c"].map(approval) } });
  await settled();
  expect(order()).toEqual(["b", "c"]);
  expect(told()).toEqual([]);
});

test("a request that cannot be read is no news, and later ones still arrive", async () => {
  replies({ error: { code: "unavailable" } });
  await settled();
  asks("a");
  expect(order()).toEqual(["a"]);
  expect(told()).toEqual([]);
});

test("an answer is sent once, and the request leaves with it", async () => {
  asks("a");
  await open("a");
  expect(useRequests.getState().shown).toBe("a");
  const done = answer("a", { kind: "decline" });
  void answer("a", { kind: "apply", changes: [1] });
  const sent = requests.filter(({ method }) => method === "mcp.answer");
  expect(sent.map(({ params }) => params)).toEqual([{ id: "a", decision: { kind: "decline" } }]);
  ends("a", "answered");
  expect(useRequests.getState().shown).toBe("a");
  replies({ result: {} });
  expect(await done).toBeNull();
  expect(useRequests.getState()).toMatchObject({ waiting: [], shown: null, answering: {} });
  expect(told()).toEqual([]);
});

test("each way in which an answer fails says why", async () => {
  for (const [code, text] of [
    ["changed", "mcp.requestChanged"],
    ["notFound", "mcp.requestUnavailable"],
  ]) {
    asks("a");
    await open("a");
    const done = answer("a", { kind: "decline" });
    replies({ error: { code } });
    await done;
    expect(order()).toEqual([]);
    expect(told()).toEqual([text]);
    useNotices.setState({ notices: [] });
  }
});

test("after another failure the dialog stays, and the user can try again", async () => {
  asks("a");
  await open("a");
  const done = answer("a", { kind: "decline" });
  replies({ error: { code: "internal" } });
  await done;
  expect(useRequests.getState()).toMatchObject({ shown: "a", answering: {} });
  expect(told()).toEqual(["error.internal"]);
  void answer("a", { kind: "decline" });
  expect(requests.filter(({ method }) => method === "mcp.answer")).toHaveLength(2);
});

test("the dialog itself says that a folder is excluded, as long as it is there", async () => {
  asks("a");
  await open("a");
  const connecting: McpDecision = { kind: "connect", access: "readOnly", folders: ["D:\\1"] };
  let done = answer("a", connecting);
  replies({ error: { code: "excluded", path: "D:\\1" } });
  expect(await done).toEqual({ code: "excluded", path: "D:\\1" });
  expect(told()).toEqual([]);
  done = answer("a", connecting);
  postpone("a");
  replies({ error: { code: "excluded" } });
  await done;
  expect(told()).toEqual(["error.excluded"]);
  // It is offered again.
  expect(nextOf(useRequests.getState())?.id).toBe("a");
});

test("a request ends while its dialog is open", async () => {
  for (const [reason, texts] of [
    ["expired", ["mcp.requestExpired"]],
    ["withdrawn", ["mcp.requestWithdrawn"]],
    ["answered", []],
  ] as const) {
    asks("a");
    await open("a");
    ends("a", reason);
    expect(useRequests.getState().shown).toBeNull();
    expect(told()).toEqual(texts);
    useNotices.setState({ notices: [] });
  }
});

test("a request from a notification of Windows is looked up when it is not known yet", async () => {
  replies({ result: { approvals: [] } });
  await settled();
  let done = openRequest("a");
  replies({ result: { approvals: [approval("a")] } });
  await done;
  expect(useRequests.getState().wanted).toBe("a");
  openWanted();
  postpone("a");
  ends("a", "answered");
  done = openRequest("a");
  replies({ result: { approvals: [] } });
  await done;
  expect(useRequests.getState().wanted).toBeNull();
  expect(told()).toEqual(["mcp.requestUnavailable"]);
});
