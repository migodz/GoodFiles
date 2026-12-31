import { expect, test } from "vitest";
import { shortName } from "./short-name";

test("a long name keeps its end", () => {
  expect(shortName("项目计划书.docx", 30)).toBe("项目计划书.docx");
  expect(shortName("2026-10-22_湖边日出与远山的倒影_最终版本.jpg", 30)).toBe(
    "2026-10-22_湖边日出…终版本.jpg",
  );
});

test("the type and two letters before it stay, however little room there is", () => {
  expect(shortName("秋季画册拍摄素材整理说明.docx", 16)).toBe("秋季画…说明.docx");
  expect(shortName("2026-10-22_lake_001.jpeg", 14)).toBe("2026-1…01.jpeg");
  // Not every dot begins a type.
  expect(shortName("Chapter 1. The beginning of it all", 12)).toBe("Chapter… all");
});
