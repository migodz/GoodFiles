import { expect, test } from "vitest";
import { archiveName, freeName, hasSeveralAtTop, unpackedName } from "./new-names";

test("a taken name gets the next free number, before the extension", () => {
  const taken = new Set(["新建文件夹", "a.txt", "a (2).txt", "v1.0"]);
  const isTaken = (name: string) => taken.has(name);
  expect(freeName("b.txt", false, isTaken)).toBe("b.txt");
  expect(freeName("a.txt", false, isTaken)).toBe("a (3).txt");
  expect(freeName("新建文件夹", true, isTaken)).toBe("新建文件夹 (2)");
  expect(freeName("v1.0", true, isTaken)).toBe("v1.0 (2)");
});

test("an archive is called like its item, or like the folder of several", () => {
  const file = { name: "Report.v2.docx", isFolder: false };
  const folder = { name: "2026.12", isFolder: true };
  expect(archiveName([file], "D:\\Work")).toBe("Report.v2");
  expect(archiveName([folder], "D:\\Work")).toBe("2026.12");
  expect(archiveName([file, folder], "D:\\Work")).toBe("Work");
  expect(archiveName([file, folder], "D:\\")).toBe("Report.v2");
  expect(archiveName([file, folder], "\\\\nas\\studio")).toBe("studio");
});

test("an archive with a single item at its top needs no folder of its own", () => {
  expect(hasSeveralAtTop(["album/", "album/1.jpg", "album/2.jpg"])).toBe(false);
  expect(hasSeveralAtTop(["1.jpg"])).toBe(false);
  expect(hasSeveralAtTop(["1.jpg", "2.jpg"])).toBe(true);
  // An empty one makes an empty folder, so that something happens.
  expect(hasSeveralAtTop([])).toBe(true);
});

test("the folder of an archive loses every ending that belongs to the format", () => {
  expect(unpackedName("photos.zip")).toBe("photos");
  expect(unpackedName("photos.TAR.gz")).toBe("photos");
  expect(unpackedName("2026.12.7z")).toBe("2026.12");
  expect(unpackedName(".tar.gz")).toBe(".tar");
  expect(unpackedName("photos")).toBe("photos");
});
