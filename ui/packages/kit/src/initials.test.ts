import { expect, test } from "vitest";
import { startsWith } from "./initials";

test.each([
  ["Rename", "re", true],
  ["Rename", "n", false],
  ["新建文件夹", "xjw", true],
  ["新建文件夹", "新建", true],
  ["删除", "sc", true],
  ["粘贴", "zt", true],
  // Two readings, and both are found.
  ["重命名", "cmm", true],
  ["重命名", "zmm", true],
  ["Word 文档", "wordw", true],
  ["打开", "dkf", false],
])("%s is found with %s: %s", (label, typed, found) => {
  expect(startsWith(label, typed)).toBe(found);
});
