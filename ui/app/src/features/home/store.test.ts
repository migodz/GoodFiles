import { expect, test } from "vitest";
import { keepsRecent } from "./keeps";
import { foldersOf, keepOrder, shownFolders } from "./store";

const A = "D:\\A";
const B = "D:\\B";
const C = "D:\\C";
const D = "D:\\D";

test("favourites come first, none is there twice and none that is excluded", () => {
  expect(foldersOf([B, A], [C, "d:\\b\\", D], [])).toEqual([B, A, C, D]);
  expect(foldersOf([B, `${C}\\below`], [C, D], [C])).toEqual([B, D]);
});

test("the order stays while the page is open", () => {
  expect(keepOrder([A, B, C], [C, D, A])).toEqual([A, C, D]);
  expect(keepOrder([], [B, A])).toEqual([B, A]);
});

test("others move up when a folder is hidden", () => {
  expect(shownFolders({ folders: [A, B, C], hidden: ["d:\\a"] }, 2)).toEqual([B, C]);
  expect(shownFolders({ folders: null, hidden: [] }, 6)).toEqual([]);
});

test("recent files are kept unless that is turned off", () => {
  expect(keepsRecent({})).toBe(true);
  expect(keepsRecent({ "settings.keepRecent": true })).toBe(true);
  expect(keepsRecent({ "settings.keepRecent": false })).toBe(false);
});
