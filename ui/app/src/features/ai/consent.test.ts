import type { AiRequest, AiStatus, ItemRef, ReadCategory } from "@goodfiles/contracts";
import { Translator } from "@goodfiles/i18n";
import { expect, test } from "vitest";
import {
  covers,
  deniedOf,
  type Grant,
  type Items,
  listOf,
  needsOf,
  type Permissions,
  questionOf,
  receiverOf,
  sameService,
  subjectOf,
  usedBy,
} from "./consent";
import en from "./messages/en.json";
import zh from "./messages/zh-CN.json";

const providers: AiStatus["providers"] = [
  { id: "sample", name: "Sample Cloud", baseUrl: "https://api.example.com/v1", models: [] },
  { id: "other", name: "", baseUrl: "", models: [] },
];
const cloud = {
  provider: "sample",
  providerName: "Sample Cloud",
  baseUrl: "https://api.example.com/v1",
  model: "sample-large",
};
const local: AiStatus = {
  enabled: true,
  place: "local",
  local: { state: "installed", bytes: 1 },
  cloud,
  providers,
};
const remote: AiStatus = { ...local, place: "cloud" };
const usual: Permissions = { names: "allow", contents: "ask", images: "ask" };
const file = (path: string): ItemRef => ({ kind: "path", path });

test("each command needs what the specification says", () => {
  const needs = (kind: AiRequest["kind"], items: Items | null = { files: 1 }) => {
    const { required, optional } = needsOf(kind, items);
    return [required.join(), optional.join()];
  };
  for (const kind of ["summarise", "translate", "extractTables", "transcribe"] as const) {
    expect(needs(kind), kind).toEqual(["names,contents", ""]);
  }
  expect(needs("findSimilar", { images: 1 })).toEqual(["names,images", ""]);
  expect(needs("findSimilar")).toEqual(["names", "contents"]);
  expect(needs("interpret", null)).toEqual(["", ""]);
  for (const kind of ["rename", "organise", "suggestNames"] as const) {
    expect(needs(kind, { images: 2 }), kind).toEqual(["names", "images"]);
    expect(needs(kind, { files: 2, folders: 1 }), kind).toEqual(["names", "contents"]);
    expect(needs(kind, { folders: 1 }), kind).toEqual(["names", ""]);
    expect(needs(kind, { images: 1, files: 1 }), kind).toEqual(["names", "contents,images"]);
    expect(needs(kind, null), kind).toEqual(["names", "contents,images"]);
  }
  // What was selected says nothing about what is found.
  expect(needs("find", { images: 1 })).toEqual(["names", "contents,images"]);
});

test("only what a command cannot go without stops it", () => {
  const summary = needsOf("summarise", { files: 1 });
  const sorting = needsOf("organise", { files: 1, images: 1 });
  expect(deniedOf(summary, usual)).toBeNull();
  expect(deniedOf(summary, { ...usual, contents: "deny" })).toBe("contents");
  expect(deniedOf(sorting, { ...usual, contents: "deny", images: "deny" })).toBeNull();
  expect(deniedOf(sorting, { ...usual, names: "deny" })).toBe("names");
  expect(usedBy(sorting, { ...usual, contents: "deny" })).toEqual(["names", "images"]);
});

test("what was allowed once counts for the same items, service and categories", () => {
  const grant: Grant = {
    subject: "a",
    service: "local",
    used: ["names", "contents"],
    asked: ["contents"],
  };
  expect(covers(grant, { ...grant })).toBe(true);
  expect(covers(grant, { ...grant, asked: [] })).toBe(true);
  expect(covers(grant, { ...grant, subject: "b" })).toBe(false);
  expect(covers(grant, { ...grant, service: "sample https://api.example.com" })).toBe(false);
  expect(covers(grant, { ...grant, asked: ["names", "contents"] })).toBe(false);
  expect(covers(grant, { ...grant, used: ["names", "contents", "images"] })).toBe(false);
  expect(covers(grant, { ...grant, used: ["contents"] })).toBe(false);
});

test("other conditions or languages leave the subject as it is, other items do not", () => {
  const find = (within: string | null, description: string): AiRequest => ({
    kind: "find",
    within,
    description,
    conditions: null,
  });
  expect(subjectOf(find("D:\\", "a"))).toBe(subjectOf(find("D:\\", "b")));
  expect(subjectOf(find("D:\\", "a"))).not.toBe(subjectOf(find(null, "a")));
  const translate = (path: string, target: string): AiRequest => ({
    kind: "translate",
    item: file(path),
    target,
  });
  expect(subjectOf(translate("a", "en"))).toBe(subjectOf(translate("a", "de")));
  expect(subjectOf(translate("a", "en"))).not.toBe(subjectOf(translate("b", "en")));
  const rename = (...paths: string[]): AiRequest => ({
    kind: "rename",
    items: paths.map(file),
    instruction: "",
    rules: null,
  });
  expect(subjectOf(rename("a", "b"))).toBe(subjectOf(rename("b", "a")));
  expect(subjectOf(rename("a", "b"))).not.toBe(subjectOf(rename("a")));
});

test("a service is its provider and its server", () => {
  const at = (baseUrl: string, provider = "sample") =>
    sameService(cloud, { ...cloud, baseUrl, provider });
  expect(at("https://api.example.com/v2")).toBe(true);
  expect(at("https://API.example.com")).toBe(true);
  expect(at("https://api.example.net/v1")).toBe(false);
  expect(at("https://api.example.com:8443/v1")).toBe(false);
  // The key would be sent for everyone to read.
  expect(at("http://api.example.com/v1")).toBe(false);
  expect(at("https://api.example.com/v1", "other")).toBe(false);
  expect(at("not an address")).toBe(false);
  expect(receiverOf(local)).toBe("local");
  expect(receiverOf(remote)).not.toBe("local");
});

test("the question names one category in its title, and lists several", () => {
  const ask = (
    kind: AiRequest["kind"],
    asked: ReadCategory[],
    items: Items | null,
    status = local,
  ) => {
    const { t } = new Translator("zh-CN", zh);
    const { title, scope, lines } = questionOf(kind, asked, items, status);
    return [t(title.text, title.values), scope, ...lines.map((line) => t(line.text, line.values))];
  };
  const here = "读取的信息仅在本机处理。";
  const items = { images: 10, files: 4, folders: 2 };
  expect(ask("rename", ["images"], { images: 10 }, remote)).toEqual([
    "允许 AI 读取 10 张图片的画面？",
    [],
    "读取的信息将发送至 Sample Cloud。",
  ]);
  expect(ask("organise", ["contents"], items)[0]).toBe("允许 AI 读取 4 个文件的内容？");
  expect(ask("organise", ["names"], items)[0]).toBe("允许 AI 读取 16 个项目的名称和属性？");
  expect(ask("organise", ["contents", "images"], items)).toEqual([
    "允许 AI 读取 14 个项目？",
    ["contents", "images"],
    here,
  ]);
  expect(ask("organise", ["names", "images"], items)[0]).toBe("允许 AI 读取 16 个项目？");
  expect(ask("organise", ["contents", "images"], null)[0]).toBe("允许 AI 读取文件？");
  // How many are read is not known, whatever is selected.
  expect(ask("findSimilar", ["images"], { images: 1 })).toEqual([
    "允许 AI 读取图片的画面？",
    [],
    "仅读取搜索范围内可能匹配的文件。",
    here,
  ]);
});

test("a changed address is named instead of the provider", () => {
  const moved = { ...remote, cloud: { ...cloud, baseUrl: "https://relay.example.net/v1" } };
  const { lines } = questionOf("summarise", ["contents"], { files: 1 }, moved);
  expect(lines.at(-1)?.values).toEqual({ provider: "relay.example.net" });
});

test("categories read as part of a sentence", () => {
  const all = ["names", "contents", "images"] as const;
  const chinese = new Translator("zh-CN", zh);
  const english = new Translator("en", en);
  expect(listOf(all, chinese)).toBe("文件名和属性、文件内容、图片画面");
  expect(listOf(all, english)).toBe("file names and properties, file content and image content");
  expect(listOf(["contents", "images"], english)).toBe("file content and image content");
});
