import { beforeEach, expect, test } from "vitest";
import { connect, type Transport } from "./bridge";
import { installFeatures } from "./feature";
import { useNotices } from "./notice";
import { loadSettings, setSetting, setSettings, useSettings } from "./settings";

/** Answers only when it is told to, as a slow disk does. */
let requests: { id: number; method: string; params?: unknown }[];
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
  installFeatures([{ id: "test", settings: { "test.color": "red", "test.size": 1 } }]);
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
  expect(useNotices.getState().notices).toEqual([]);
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

test("changes that belong together are stored with one request, and return together", async () => {
  const both = () => {
    const { "test.color": first, "test.size": second } = useSettings.getState();
    return [first, second];
  };
  const values = { "test.color": "green", "test.size": 2 };
  void setSettings(values);
  expect(requests).toMatchObject([{ method: "settings.set", params: { values } }]);
  expect(both()).toEqual(["green", 2]);
  // One of them is changed again in the meantime.
  void setSetting("test.size", 3);
  answer(false);
  await settled();
  expect(both()).toEqual(["red", 3]);
  answer(false);
  await settled();
  expect(both()).toEqual(["red", 1]);
  expect(useNotices.getState().notices).toHaveLength(1);
});
