import { expect, test } from "vitest";
import { foldPath, isRoot, isSame, isWithin, nameOf } from "./paths";

test("a folder contains itself and what is below it, whatever the letter case", () => {
  expect(isWithin("D:\\Work\\2026", "d:\\work")).toBe(true);
  expect(isWithin("D:\\Work\\", "D:\\Work")).toBe(true);
  expect(isWithin("D:\\Works", "D:\\Work")).toBe(false);
  expect(isWithin("D:\\Work", "D:\\")).toBe(true);
  expect(isWithin("\\\\nas\\studio2", "\\\\nas\\studio")).toBe(false);
  expect(isSame("D:\\", "d:")).toBe(true);
});

test("drives and shares are not folders of their own", () => {
  for (const path of ["D:\\", "D:", "\\\\nas\\studio", "\\\\nas\\studio\\"]) {
    expect(isRoot(path), path).toBe(true);
    expect(nameOf(path)).toBe(path);
  }
  expect(isRoot("D:\\Work")).toBe(false);
  expect(nameOf("\\\\nas\\studio\\Photos\\")).toBe("Photos");
});

test("a long path keeps where it begins and its last two names", () => {
  expect(foldPath("D:\\工作\\归档\\2025\\财务")).toBe("D:\\…\\2025\\财务");
  expect(foldPath("\\\\nas\\studio\\a\\b\\c")).toBe("\\\\nas\\studio\\…\\b\\c");
  expect(foldPath("D:\\个人\\证件")).toBe("D:\\个人\\证件");
});
