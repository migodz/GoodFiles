import { expect, test } from "vitest";
import { typeOf } from "./type-name";

test("types are named by their extension, in any case and spelling", () => {
  expect(typeOf("报告.PDF", "pdf")).toEqual({ type: "pdf", extension: "PDF" });
  expect(typeOf("a.JPEG", "image").type).toBe("jpg");
  expect(typeOf("a.tar.7z", "archive").type).toBe("sevenZip");
  expect(typeOf("DSC1.ARW", "image")).toEqual({ type: "raw", extension: "ARW" });
});

test("others have their extension in the name, and some have none", () => {
  expect(typeOf("a.blend", "other")).toEqual({ type: "generic", extension: "BLEND" });
  expect(typeOf("LICENSE", "text").type).toBe("file");
  expect(typeOf(".gitignore", "text").type).toBe("file");
  expect(typeOf("旧版 1.0", "folder").type).toBe("folder");
});
