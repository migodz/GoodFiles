import { afterEach, beforeEach, expect, test, vi } from "vitest";
import { TAKES_MS, testHost } from "./test-host";

beforeEach(() => void vi.useFakeTimers());
afterEach(() => void vi.useRealTimers());

const settled = () => vi.advanceTimersByTimeAsync(TAKES_MS * 5);

async function start() {
  const listed = new Set(["D:\\a", "D:\\b", "D:\\c", "D:\\d", "D:\\e"]);
  let last = 0;
  const host = await testHost({
    "library.forgetRecent": ({ paths }) => {
      const gone = paths.filter((path) => listed.delete(path));
      return { forgotten: gone.length > 0 ? String(++last) : null };
    },
    "library.restoreRecent": () => ({}),
  });
  const { forget, dropRemoved } = await import("./forget");
  const { useNotices } = await import("../../core/notice");
  const notices = () => useNotices.getState().notices.filter(({ leaving }) => !leaving);
  return { host, forget, dropRemoved, notices, listed };
}

test("nothing is said when nothing was removed", async () => {
  const { forget, notices } = await start();
  void forget(["D:\\a"]);
  void forget(["D:\\a"]);
  await settled();
  expect(notices().map(({ values }) => values)).toEqual([{ count: 1 }]);
});

test("removals in a row are one notice, which brings all of them back", async () => {
  const { forget, notices, host, listed } = await start();
  for (const path of [...listed]) {
    void forget([path]);
    await settled();
  }
  expect(notices().map(({ values }) => values)).toEqual([{ count: 5 }]);
  void notices()[0]?.action?.run();
  await settled();
  expect(host.sent("library.restoreRecent").map(({ forgotten }) => forgotten)).toEqual([
    "1",
    "2",
    "3",
    "4",
    "5",
  ]);
});

test("the notice goes when the host cannot bring anything back", async () => {
  const { forget, dropRemoved, notices, host } = await start();
  void forget(["D:\\a"]);
  await settled();
  dropRemoved();
  expect(notices()).toEqual([]);
  void forget(["D:\\b"]);
  await settled();
  expect(notices().map(({ values }) => values)).toEqual([{ count: 1 }]);
  host.emit("settings.changed", { values: { "settings.keepRecent": false }, reset: [] });
  expect(notices()).toEqual([]);
});
