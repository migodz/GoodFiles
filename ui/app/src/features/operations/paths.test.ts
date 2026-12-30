import type { Location } from "@goodfiles/contracts";
import { expect, test } from "vitest";
import { parentPath, pathSteps, shortSteps } from "./paths";

const location = (path: string, label: string): Location => ({
  kind: "fixed",
  path,
  label,
  online: true,
  totalBytes: null,
  freeBytes: null,
});
const locations = [location("D:\\", "Data (D:)"), location("\\\\nas\\studio", "Studio NAS")];

test("a drive and a share are named as in the sidebar", () => {
  expect(pathSteps("D:\\Work\\Album", locations)).toEqual(["Data (D:)", "Work", "Album"]);
  expect(pathSteps("D:\\", locations)).toEqual(["Data (D:)"]);
  expect(pathSteps("\\\\nas\\studio\\Backup", locations)).toEqual(["Studio NAS", "Backup"]);
});

test("unknown roots stay as they are", () => {
  expect(pathSteps("E:\\Work", locations)).toEqual(["E:", "Work"]);
  expect(pathSteps("\\\\pc\\share\\Work", locations)).toEqual(["\\\\pc\\share", "Work"]);
});

test("long paths keep the first step and the last two", () => {
  expect(shortSteps(["D", "a", "b", "c"])).toEqual(["D", "a", "b", "c"]);
  expect(shortSteps(["D", "a", "b", "c", "d"])).toEqual(["D", "…", "c", "d"]);
});

test("the parent of an item", () => {
  expect(parentPath("D:\\Work\\a.txt")).toBe("D:\\Work");
  expect(parentPath("D:\\a.txt")).toBe("D:\\");
  expect(parentPath("D:\\")).toBe("D:\\");
  expect(parentPath("\\\\nas\\studio\\a.txt")).toBe("\\\\nas\\studio");
});
