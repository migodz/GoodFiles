import type { Location, LocationKind } from "@goodfiles/contracts";
import { Translator } from "@goodfiles/i18n";
import { expect, test, vi } from "vitest";
import { fullDate, parentFolder, placeText, shortDate, shortName } from "./place-text";

vi.mock("../../core/params", () => ({ now: () => new Date("2026-12-30T11:00") }));

const location = (kind: LocationKind, path: string, label: string): Location => ({
  kind,
  path,
  label,
  online: true,
  totalBytes: null,
  freeBytes: null,
});
const locations = [
  location("fixed", "D:\\", "数据 (D:)"),
  location("network", "\\\\nas\\studio", "工作室 NAS"),
];

test("the folder of a path", () => {
  expect(parentFolder("D:\\工作\\计划.docx")).toBe("D:\\工作");
  expect(parentFolder("D:\\计划.docx")).toBe("D:\\");
  expect(parentFolder("D:\\")).toBeNull();
  expect(parentFolder("\\\\nas\\studio\\a.mp4")).toBe("\\\\nas\\studio\\");
  expect(parentFolder("\\\\nas\\studio")).toBeNull();
});

test("a place is written in a few words", () => {
  expect(placeText("D:\\", locations)).toBe("数据 (D:)");
  expect(placeText("D:\\工作\\归档\\2025", locations)).toBe("工作 / 归档 / 2025");
  expect(placeText("D:\\工作\\项目\\归档\\2025", locations)).toBe("工作 / … / 归档 / 2025");
  expect(placeText("\\\\nas\\studio\\", locations)).toBe("工作室 NAS");
  expect(placeText("\\\\nas\\studio\\备份", locations)).toBe("工作室 NAS / 备份");
  expect(placeText("E:\\", locations)).toBe("E:");
});

test("dates are short in results and complete in the preview", () => {
  const zh = new Translator("zh-CN", {
    "command-bar.today": "今天",
    "command-bar.dateAt": "{day} {time}",
  });
  const en = new Translator("en", {});
  expect(shortDate(new Date("2026-12-30T00:01"), zh)).toBe("今天");
  expect(shortDate(new Date("2026-08-02T09:30"), zh)).toBe("8 月 2 日");
  expect(shortDate(new Date("2025-09-12T09:30"), zh)).toBe("2025 年 9 月");
  expect(shortDate(new Date("2025-09-12T09:30"), en)).toBe("Sep 2025");
  expect(fullDate(new Date("2025-09-12T09:30"), zh)).toBe("2025 年 9 月 12 日 09:30");
});

test("a long name keeps its end", () => {
  expect(shortName("项目计划书.docx", 30)).toBe("项目计划书.docx");
  expect(shortName("2026-10-22_湖边日出与远山的倒影_最终版本.jpg", 30)).toBe(
    "2026-10-22_湖边日出…终版本.jpg",
  );
});
