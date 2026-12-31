import { beforeEach, expect, test, vi } from "vitest";
import { connect, type Transport } from "../../core/bridge";
import { installFeatures } from "../../core/feature";
import { loadSettings, useSettings } from "../../core/settings";
import { startFirstUse, useFirstUse } from "./first-use";

const read = vi.hoisted(() => vi.fn());
vi.mock("./steps", () => {
  read();
  return { Steps: () => null };
});

let receive: Parameters<Transport["start"]>[0];
async function start(values: Record<string, unknown>): Promise<boolean> {
  connect({
    start: (to) => {
      receive = to;
    },
    send: ({ id }) => queueMicrotask(() => receive.message({ id, result: { values } })),
  });
  useSettings.setState({}, true);
  await loadSettings();
  const started = startFirstUse();
  // Decided at once, before the first drawing.
  const { open } = useFirstUse.getState();
  await started;
  return open;
}

beforeEach(() => {
  installFeatures([{ id: "test", settings: { "test.color": "red" } }]);
  useFirstUse.setState({ open: false, Steps: null });
});

test("later starts do not show it, and read nothing of it", async () => {
  expect(await start({ "onboarding.done": true })).toBe(false);
  // From a version without it.
  expect(await start({ "test.color": "red" })).toBe(false);
  expect(read).not.toHaveBeenCalled();
});

test("the first start shows it, and so does one after it was not finished", async () => {
  expect(await start({})).toBe(true);
  expect(useFirstUse.getState().Steps).not.toBeNull();
  useFirstUse.setState({ open: false });
  expect(await start({ "onboarding.done": false, "test.color": "blue" })).toBe(true);
});

test("it goes when it is finished in another window", async () => {
  await start({});
  receive.message({
    event: "settings.changed",
    data: { values: { "onboarding.done": true }, reset: [] },
  });
  expect(useFirstUse.getState().open).toBe(false);
});
