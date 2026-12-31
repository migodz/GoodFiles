// What the home page does while the host answers late, fails or changes something by itself.
import type { RecentItem } from "@goodfiles/contracts";
import { afterEach, beforeEach, expect, test, vi } from "vitest";
import { TAKES_MS, testHost } from "./test-host";

beforeEach(() => void vi.useFakeTimers());
afterEach(() => void vi.useRealTimers());

const folder = (path: string): RecentItem => ({ path, folder: true, kind: "folder", openedMs: 1 });
const file = (path: string): RecentItem => ({ path, folder: false, kind: "text", openedMs: 1 });
const FOLDERS = ["D:\\A", "D:\\B", "D:\\C", "D:\\D", "D:\\E"];
const settled = () => vi.advanceTimersByTimeAsync(TAKES_MS * 20);

/** A host that remembers hidden folders and whether records are kept. */
async function start({ keeps = true, hidden = [] as string[] } = {}) {
  const state = {
    keeps,
    hidden,
    used: FOLDERS,
    files: ["D:\\a.txt"],
    failHidden: 0,
    failSave: 0,
    tells: true,
  };
  const list = (paths: readonly string[], item: (path: string) => RecentItem) => ({
    items: state.keeps ? paths.map(item) : [],
    total: state.keeps ? paths.length : 0,
  });
  const host = await testHost({
    "settings.get": () => ({ values: { "settings.keepRecent": state.keeps } }),
    "settings.set": ({ values }) => {
      state.keeps = values["settings.keepRecent"] !== false;
      host.emit("settings.changed", { values, reset: [] });
      return {};
    },
    "library.recent": () => list(state.files, file),
    "library.frequent": () => list(state.used, folder),
    "library.hiddenFolders": () => {
      if (state.failHidden > 0) {
        state.failHidden -= 1;
        throw new Error();
      }
      return { paths: state.hidden };
    },
    "library.setHiddenFolders": ({ paths }) => {
      if (state.failSave > 0) {
        state.failSave -= 1;
        throw new Error();
      }
      state.hidden = paths;
      if (state.tells) host.changed();
      return {};
    },
  });
  const { loadSettings, setSetting } = await import("../../core/settings");
  const loading = loadSettings();
  await settled();
  await loading;
  const home = await import("./store");
  return { host, state, home, setSetting };
}

test("several folders that are hidden one after the other all stay hidden", async () => {
  for (const pause of [5, 15, 25, 35, 45, 60]) {
    const { home, state } = await start();
    home.enterHome();
    await settled();
    for (const path of FOLDERS) {
      home.setFolderShown(path, false);
      expect(home.useHome.getState().hidden).toContain(path);
      await vi.advanceTimersByTimeAsync(pause);
    }
    await settled();
    expect(state.hidden).toEqual(FOLDERS);
    expect(home.useHome.getState().hidden).toEqual(FOLDERS);
  }
});

test("folders hidden before stay hidden although they could not be read at first", async () => {
  const { home, state } = await start({ hidden: ["D:\\A", "D:\\B"] });
  state.failHidden = 1;
  home.enterHome();
  await settled();
  home.setFolderShown("D:\\C", false);
  await settled();
  expect(state.hidden).toEqual(["D:\\A", "D:\\B", "D:\\C"]);
});

test("a folder that cannot be hidden comes back", async () => {
  const { home, state } = await start({ hidden: ["D:\\A"] });
  home.enterHome();
  await settled();
  state.failSave = 1;
  home.setFolderShown("D:\\B", false);
  home.setFolderShown("D:\\C", false);
  expect(home.useHome.getState().hidden).toEqual(["D:\\A", "D:\\B", "D:\\C"]);
  await settled();
  expect(home.useHome.getState().hidden).toEqual(["D:\\A", "D:\\C"]);
  expect(state.hidden).toEqual(["D:\\A", "D:\\C"]);
  const { useNotices } = await import("../../core/notice");
  expect(useNotices.getState().notices).toHaveLength(1);
});

test("records are read once they are kept again, and are gone once they are not", async () => {
  const { home, setSetting } = await start({ keeps: false });
  home.enterHome();
  await settled();
  expect(home.useHome.getState()).toMatchObject({ keeps: false, recent: [], folders: [] });

  void setSetting("settings.keepRecent", true);
  await settled();
  expect(home.useHome.getState()).toMatchObject({ keeps: true, folders: FOLDERS });
  expect(home.useHome.getState().recent).toHaveLength(1);

  void setSetting("settings.keepRecent", false);
  await settled();
  expect(home.useHome.getState()).toMatchObject({ keeps: false, recent: [] });
  // Read while the page is on screen, so none that is still there changes its place.
  expect(home.useHome.getState().folders).toEqual([]);
});

test("an answer that is older than another one does not replace it", async () => {
  const { home, state, host } = await start();
  home.enterHome();
  await settled();
  host.answersAfter(TAKES_MS * 5);
  state.used = ["D:\\A"];
  state.files = [];
  host.changed();
  await vi.advanceTimersByTimeAsync(TAKES_MS * 0.7);
  host.answersAfter(TAKES_MS);
  state.used = ["D:\\A", "D:\\New"];
  state.files = ["D:\\new.txt"];
  host.changed();
  await settled();
  expect(home.useHome.getState().folders).toEqual(["D:\\A", "D:\\New"]);
  expect(home.useHome.getState().recent).toEqual([file("D:\\new.txt")]);
});

test("an answer from before a folder was hidden does not bring it back", async () => {
  const { home, state, host } = await start();
  // The host says that something has changed only much later.
  state.tells = false;
  home.enterHome();
  await settled();
  host.answersAfter(TAKES_MS * 5);
  host.changed();
  await vi.advanceTimersByTimeAsync(TAKES_MS * 0.7);
  host.answersAfter(TAKES_MS);
  home.setFolderShown("D:\\A", false);
  await settled();
  expect(home.useHome.getState().hidden).toEqual(["D:\\A"]);
  home.setFolderShown("D:\\B", false);
  await settled();
  expect(state.hidden).toEqual(["D:\\A", "D:\\B"]);
});

test("folders keep their places while the page is open, and find new ones when it opens", async () => {
  const { home, state, host } = await start();
  const leave = home.enterHome();
  await vi.advanceTimersByTimeAsync(1000);
  state.used = FOLDERS.toReversed();
  host.changed();
  await settled();
  expect(home.useHome.getState().folders).toEqual(FOLDERS);
  leave();
  host.changed();
  const before = host.sent("library.frequent").length;
  await settled();
  expect(host.sent("library.frequent")).toHaveLength(before);
  home.enterHome();
  await settled();
  expect(host.sent("library.frequent")).toHaveLength(before + 1);
  expect(home.useHome.getState().folders).toEqual(FOLDERS.toReversed());
});
