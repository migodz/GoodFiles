import type { McpClient } from "@goodfiles/contracts";
import { Translator } from "@goodfiles/i18n";
import { afterEach, beforeEach, expect, test, vi } from "vitest";
import settingsEn from "../settings/messages/en.json";
import settingsZh from "../settings/messages/zh-CN.json";
import { appText, moreAbout, sameNames } from "./apps";
import en from "./messages/en.json";
import zh from "./messages/zh-CN.json";

const chinese = new Translator("zh-CN", { ...settingsZh, ...zh });
const english = new Translator("en", { ...settingsEn, ...en });
const client = (change: Partial<McpClient> = {}): McpClient => ({
  id: "a",
  name: "Editor",
  kind: "codeEditor",
  program: "C:\\Editor\\editor.exe",
  access: "readOnly",
  folders: ["D:\\工作"],
  lastUsedMs: new Date(2026, 0, 2, 10, 55).getTime(),
  ...change,
});

beforeEach(() => void vi.useFakeTimers({ now: new Date(2026, 0, 2, 11, 0) }));
afterEach(() => void vi.useRealTimers());

test("says when an application was here and what it can see", () => {
  expect(appText(client(), chinese)).toBe("5 分钟前使用，可访问 D:\\工作");
  expect(appText(client(), english)).toBe("Used 5 minutes ago. Can access D:\\工作");
  const two = client({ folders: ["D:\\1", "D:\\2"] });
  expect(appText(two, chinese)).toBe("5 分钟前使用，可访问 2 个文件夹");
  expect(appText(two, english)).toBe("Used 5 minutes ago. Can access 2 folders");
  expect(appText(client({ lastUsedMs: null }), chinese)).toBe("从未使用");
  expect(appText(client({ folders: [] }), chinese)).toBe("没有可访问的文件夹");
  expect(appText(client(), chinese, "D:\\…\\封面")).toBe("5 分钟前使用，可访问 D:\\…\\封面");
});

test("names are the same however they are written", () => {
  const all = [
    client(),
    client({ id: "b", name: "editor " }),
    client({ id: "c", name: "Another" }),
  ];
  expect([...sameNames(all)]).toEqual(["a", "b"]);
});

test("the tooltip has what the line does not say", () => {
  expect(moreAbout(client(), false)).toEqual([]);
  expect(moreAbout(client(), true)).toEqual(["C:\\Editor\\editor.exe"]);
  expect(moreAbout(client({ program: null }), true)).toEqual([]);
  expect(moreAbout(client({ folders: ["D:\\1", "D:\\2"] }), true)).toEqual([
    "D:\\1",
    "D:\\2",
    "C:\\Editor\\editor.exe",
  ]);
  expect(moreAbout(client({ lastUsedMs: null }), false)).toEqual(["D:\\工作"]);
});
