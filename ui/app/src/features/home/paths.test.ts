import { expect, test } from "vitest";
import { foldersAbove, isInside, nameParts, pathKey, rootOf } from "./paths";

test("paths are compared as Windows does", () => {
  expect(pathKey("D:\\Work\\")).toBe(pathKey("d:\\work"));
  expect(isInside("D:\\Work\\Plan.docx", ["d:\\work"])).toBe(true);
  expect(isInside("D:\\Work", ["D:\\Work"])).toBe(true);
  expect(isInside("D:\\Workshop\\Plan.docx", ["D:\\Work"])).toBe(false);
  expect(isInside("D:\\Work", [])).toBe(false);
});

test("a name is divided before its extension", () => {
  expect(nameParts("D:\\a\\画册版式 V3.pdf", false)).toEqual({
    name: "画册版式 V3.pdf",
    extension: ".pdf",
  });
  expect(nameParts("D:\\a\\V1.2", true).extension).toBe("");
  expect(nameParts("D:\\a\\.gitignore", false).extension).toBe("");
  expect(nameParts("D:\\a\\README", false).extension).toBe("");
});

test("the folders above leave out the drive where they can", () => {
  expect(foldersAbove("D:\\工作\\秋季画册项目\\计划.docx")).toEqual(["工作", "秋季画册项目"]);
  expect(foldersAbove("D:\\计划.docx")).toEqual(["D:"]);
  expect(foldersAbove("\\\\nas\\studio\\a.mp4")).toEqual(["\\\\nas\\studio"]);
});

test("a share is one place of its own", () => {
  expect(rootOf("\\\\nas\\studio\\a\\b.mp4")).toBe("\\\\nas\\studio");
  expect(rootOf("D:\\a\\b.mp4")).toBe("D:\\");
});
