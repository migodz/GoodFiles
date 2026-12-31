import { beforeEach, expect, test, vi } from "vitest";
import { type CommandSpec, type Feature, installFeatures } from "../../core/feature";
import { useSettings } from "../../core/settings";
import { groupOf, readSections } from "./items";
import messages from "./messages/zh-CN.json";

// Some features listen to the window as soon as they are read.
vi.hoisted(() => {
  vi.stubGlobal("addEventListener", () => {});
  vi.stubGlobal("matchMedia", () => ({ matches: false, addEventListener: () => {} }));
});

const known: Record<string, string> = messages;
const text = { t: (key: string) => known[key] ?? key, has: (key: string) => key in known };
const files = import.meta.glob<{ default: Feature }>("../*/index.ts", { eager: true });
const all = Object.values(files).map((file) => file.default);
const install = (...commands: Pick<CommandSpec, "id" | "group" | "shortcuts">[]) =>
  installFeatures([
    { id: "test", commands: commands.map((command) => ({ ...command, run: () => {} })) },
  ]);

beforeEach(() => useSettings.setState({}, true));

test("every command stands in exactly one group, under its own or its approved name", () => {
  installFeatures(all);
  const listed = readSections(text).flatMap(({ items }) => items);
  const registered = all.flatMap(({ commands = [] }) => commands.map(({ id }) => id));
  expect(registered.length).toBeGreaterThan(15);
  expect(
    listed
      .filter(({ kind }) => kind === "command")
      .map(({ id }) => id)
      .toSorted(),
  ).toEqual(registered.toSorted());
  expect(new Set(listed.map(({ title }) => title)).size).toBe(listed.length);
});

test("the commands that are there stand where the design has them", () => {
  installFeatures(all);
  const titles = (group: string) =>
    readSections(text)
      .find((section) => section.group === group)
      ?.items.map(({ id }) => id);
  expect(titles("search")).toEqual([
    "search.open",
    "globalSearch",
    "settings.open",
    "shortcuts.open",
  ]);
  expect(titles("navigation")).toEqual([
    "frame.back",
    "frame.forward",
    "folder.up",
    "frame.nextTab",
    "frame.previousTab",
    "frame.nextArea",
    "frame.previousArea",
    "folder.refresh",
  ]);
  expect(titles("windows")).toEqual([
    "frame.newTab",
    "frame.closeTab",
    "frame.toggleSidebar",
    "frame.tabs",
  ]);
  expect(titles("files")?.[0]).toBe("folder.open");
});

test("a command that nobody has thought of here is listed at the end", () => {
  install({ id: "operations.shred" }, { id: "operations.rename" }, { id: "news.read" });
  const sections = readSections(text);
  const [search, last] = [sections[0], sections[1]];
  expect(search?.items.map(({ id }) => id)).toEqual(["globalSearch", "news.read"]);
  expect(last?.items.map(({ title }) => title)).toEqual(["重命名", "operations.command.shred"]);
});

test("the group of a command goes before what its name says", () => {
  expect(groupOf({ id: "operations.delete" })).toBe("files");
  expect(groupOf({ id: "viewer.delete" })).toBe("viewer");
  expect(groupOf({ id: "gallery.zoomIn", group: "quickPreview" })).toBe("quickPreview");
  install({ id: "viewer.open" });
  // Not the name for opening a file.
  expect(readSections(text).at(-1)?.items[0]?.title).toBe("viewer.command.open");
});

test("each group has a title", () => {
  for (const { title } of readSections(text)) expect(text.has(title), title).toBe(true);
});
