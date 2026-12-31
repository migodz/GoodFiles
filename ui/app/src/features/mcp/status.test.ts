import type { McpClient, McpStatus } from "@goodfiles/contracts";
import { beforeEach, expect, test } from "vitest";
import { connect, type Transport } from "../../core/bridge";
import { useNotices } from "../../core/notice";
import { readMcpStatus, updateClient, useMcp } from "./status";

const client: McpClient = {
  id: "a",
  name: "A",
  kind: "other",
  program: null,
  access: "readOnly",
  folders: ["D:\\1"],
  lastUsedMs: null,
};
const status = (change: Partial<McpClient> = {}): McpStatus => ({
  enabled: true,
  error: null,
  connectCommand: "goodfiles mcp --stdio",
  clients: [{ ...client, ...change }],
});

let requests: { id: number; method: string; params?: unknown }[];
let receive: Parameters<Transport["start"]>[0];
const settled = () => new Promise((resolve) => setTimeout(resolve));
/** What the page shows. */
const shown = () => ({
  ...useMcp.getState().status?.clients[0],
  ...useMcp.getState().changing.a,
});

beforeEach(() => {
  requests = [];
  connect({
    start: (to) => {
      receive = to;
    },
    send: (request) => requests.push(request),
  });
  useMcp.setState({ status: status(), changing: {}, unavailable: false });
  useNotices.setState({ notices: [] });
});

test("an answer does not replace news that came after the question", async () => {
  const read = readMcpStatus();
  receive.message({ event: "mcp.statusChanged", data: status({ access: "disabled" }) });
  receive.message({ id: requests[0]?.id, result: status() });
  await read;
  expect(shown().access).toBe("disabled");
});

test("a change is shown at once, and the next one builds on what became of it", async () => {
  void updateClient("a", { access: "readAndOrganise" });
  const last = updateClient("a", { folders: ["D:\\1", "D:\\2"] });
  await settled();
  expect(shown()).toMatchObject({ access: "readAndOrganise", folders: ["D:\\1", "D:\\2"] });
  expect(requests).toHaveLength(1);
  expect(requests[0]?.params).toEqual({ id: "a", access: "readAndOrganise", folders: ["D:\\1"] });
  receive.message({ id: requests[0]?.id, error: { code: "internal" } });
  await settled();
  // The first was refused, so the second does not ask for it again.
  expect(requests[1]?.params).toEqual({
    id: "a",
    access: "readOnly",
    folders: ["D:\\1", "D:\\2"],
  });
  receive.message({ id: requests[1]?.id, result: status({ folders: ["D:\\1", "D:\\2"] }) });
  await last;
  expect(shown()).toMatchObject({ access: "readOnly", folders: ["D:\\1", "D:\\2"] });
  expect(useNotices.getState().notices).toHaveLength(1);
});

test("a change that is refused goes back to what the host has", async () => {
  const change = updateClient("a", { access: "disabled" });
  await settled();
  expect(shown().access).toBe("disabled");
  receive.message({ id: requests[0]?.id, error: { code: "internal" } });
  await change;
  expect(shown().access).toBe("readOnly");
  expect(useMcp.getState().changing).toEqual({});
});

test("nothing is asked for an application that has gone", async () => {
  useMcp.setState({ status: { ...status(), clients: [] } });
  await updateClient("a", { access: "disabled" });
  expect(requests).toEqual([]);
  expect(useMcp.getState().changing).toEqual({});
});
