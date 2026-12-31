import { beforeEach, expect, test } from "vitest";
import { connect, type Transport } from "./bridge";
import { installFeatures } from "./feature";
import { useNotices } from "./notice";
import { loadSettings, setSetting, useSettings } from "./settings";

/** Answers only when it is told to, as a slow disk does. */
let requests: { id: number; method: string }[];
let receive: Parameters<Transport["start"]>[0];
const answer = (ok: boolean) => {
  const { id } = requests.shift() ?? {};
  receive.message(ok ? { id, result: {} } : { id, error: { code: "diskFull" } });
};
const changed = (values: Record<string, unknown>, reset: string[] = []) =>
  receive.message({ event: "settings.changed", data: { values, reset } });
const color = () => useSettings.getState()["test.color"];
const settled = () => new Promise((resolve) => setTimeout(resolve));

beforeEach(async () => {
  requests = [];
  installFeatures([{ id: "test", settings: { "test.color": "red" } }]);
  connect({
    start: (to) => {
      receive = to;
    },
    send: (request) => requests.push(request),
  });
  const loaded = loadSettings();
  receive.message({ id: requests.shift()?.id, result: { values: {} } });
  await loaded;
  useNotices.setState({ notices: [] });
});

test("when several changes fail, what is stored returns, and not one of them", async () => {
  void setSetting("test.color", "green");
  void setSetting("test.color", "blue");
  expect(color()).toBe("blue");
  answer(false);
  await settled();
  // The newer one may still succeed.
  expect(color()).toBe("blue");
  expect(useNotices.getState().notices).toHaveLength(0);
  answer(false);
  await settled();
  expect(color()).toBe("red");
  expect(useNotices.getState().notices).toHaveLength(1);
});

test("a change that fails returns to the one stored before it", async () => {
  void setSetting("test.color", "green");
  void setSetting("test.color", "blue");
  answer(true);
  answer(false);
  await settled();
  expect(color()).toBe("green");
});

test("news of an earlier change does not replace a newer one", async () => {
  void setSetting("test.color", "green");
  void setSetting("test.color", "blue");
  changed({ "test.color": "green" });
  expect(color()).toBe("blue");
  answer(true);
  changed({ "test.color": "blue" });
  answer(true);
  await settled();
  expect(color()).toBe("blue");
});

test("changes in other windows arrive here", () => {
  changed({ "test.color": "green" });
  expect(color()).toBe("green");
  changed({}, ["test.color"]);
  expect(color()).toBe("red");
});
