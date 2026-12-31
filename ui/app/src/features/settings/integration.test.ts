import { beforeEach, expect, test } from "vitest";
import { connect, type Transport } from "../../core/bridge";
import { useNotices } from "../../core/notice";
import { readIntegration, setIntegration, useIntegration } from "./integration";

/** Windows, which answers only when it is told to. */
let windows = { defaultFileManager: false, startWithWindows: true };
let requests: { id: number; method: string; params: typeof windows }[] = [];
let receive: Parameters<Transport["start"]>[0];
const settled = () => new Promise((resolve) => setTimeout(resolve));
async function answer(ok = true) {
  const request = requests.shift();
  if (!request) throw new Error("Nothing was asked");
  const { id, method, params } = request;
  if (ok && method === "shell.setIntegration") windows = params;
  receive.message(ok ? { id, result: windows } : { id, error: { code: "accessDenied" } });
  await settled();
}
/** What the switches show. */
const shown = () => {
  const { integration, changing } = useIntegration.getState();
  return { ...integration, ...changing };
};
const said = () => useNotices.getState().notices.length > 0;

beforeEach(async () => {
  requests = [];
  windows = { defaultFileManager: false, startWithWindows: true };
  connect({
    start: (to) => {
      receive = to;
    },
    send: (request) => requests.push(request as (typeof requests)[number]),
  });
  useNotices.setState({ notices: [] });
  void readIntegration();
  await settled();
  await answer();
});

test("a second change waits for the first and does not undo it", async () => {
  void setIntegration("defaultFileManager", true);
  void setIntegration("startWithWindows", false);
  await settled();
  expect(requests).toHaveLength(1);
  // Both are shown at once.
  expect(shown()).toEqual({ defaultFileManager: true, startWithWindows: false });
  await answer();
  expect(useIntegration.getState().changing).toEqual({ startWithWindows: false });
  await answer();
  expect(windows).toEqual({ defaultFileManager: true, startWithWindows: false });
  expect(shown()).toEqual(windows);
});

test("the second change does not repeat what was refused before", async () => {
  void setIntegration("defaultFileManager", true);
  void setIntegration("startWithWindows", false);
  await settled();
  await answer(false);
  expect(said()).toBe(true);
  // Asks what became of it.
  expect(requests[0]?.method).toBe("shell.integration");
  await answer();
  expect(shown()).toEqual({ defaultFileManager: false, startWithWindows: false });
  await answer();
  expect(windows).toEqual({ defaultFileManager: false, startWithWindows: false });
});

test("when both are refused, the switches are as they were", async () => {
  void setIntegration("defaultFileManager", true);
  void setIntegration("startWithWindows", false);
  await settled();
  for (const ok of [false, true, false, true]) await answer(ok);
  expect(shown()).toEqual({ defaultFileManager: false, startWithWindows: true });
});

test("what belongs together is taken back together", async () => {
  let fail: (stored: boolean) => void = () => undefined;
  void setIntegration(
    "startWithWindows",
    false,
    () =>
      new Promise((resolve) => {
        fail = resolve;
      }),
  );
  await settled();
  await answer();
  // Still going on, until both are stored.
  expect(useIntegration.getState().changing).toEqual({ startWithWindows: false });
  fail(false);
  await settled();
  await answer();
  expect(windows.startWithWindows).toBe(true);
  expect(useIntegration.getState().changing).toEqual({});
});

test("a switch that is still changing takes no other change", async () => {
  void setIntegration("defaultFileManager", true);
  void setIntegration("defaultFileManager", false);
  await settled();
  await answer();
  expect(requests).toHaveLength(0);
  expect(windows.defaultFileManager).toBe(true);
});
