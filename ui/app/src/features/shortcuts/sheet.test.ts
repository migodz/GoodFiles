import { beforeEach, expect, test } from "vitest";
import { type CommandSpec, installFeatures } from "../../core/feature";
import { useSettings } from "../../core/settings";
import { readSections } from "./items";
import { linesOf } from "./sheet";

const text = { t: (key: string) => key, has: () => false };
const run = () => {};
const commands: CommandSpec[] = [
  { id: "split.copyRight", group: "split", shortcuts: ["Ctrl+Shift+Right"], run },
  { id: "split.copyLeft", group: "split", shortcuts: ["Ctrl+Shift+Left"], run },
  { id: "operations.undo", shortcuts: ["Ctrl+Z"], run },
  { id: "operations.redo", shortcuts: ["Ctrl+Y", "Ctrl+Shift+Z"], run },
  { id: "folder.sortByName", run },
];
const keys = [{ id: "folder.filterFolder", group: "search" as const }];
const lines = (group: string, global: string | null | undefined = null) => {
  const section = readSections(text).find((each) => each.group === group);
  return section ? linesOf(section, global, text).map((line) => [line.title, line.shortcuts]) : [];
};

beforeEach(() => {
  useSettings.setState({}, true);
  installFeatures([{ id: "test", commands, keys }]);
});

test("what belongs together is one line, each with its first shortcut", () => {
  expect(lines("files")).toEqual([["shortcuts.undoRedo", ["Ctrl+Z", "Ctrl+Y"]]]);
  expect(lines("split")).toEqual([
    ["shortcuts.copyToOtherPane", ["Ctrl+Shift+Right", "Ctrl+Shift+Left"]],
  ]);
});

test("without its shortcut, one of the two leaves the line", () => {
  useSettings.setState({
    "shortcuts.custom": { "operations.undo": [], "split.copyLeft": ["F7"] },
    "shortcuts.scheme": "custom",
  });
  expect(lines("files")).toEqual([["operations.command.redo", ["Ctrl+Y"]]]);
  expect(lines("split")).toEqual([["shortcuts.copyToOtherPane", ["Ctrl+Shift+Right", "F7"]]]);
});

test("what has no shortcut is left out, and what can be typed is not", () => {
  expect(lines("view")).toEqual([]);
  expect(lines("search")).toEqual([["folder.keys.filterFolder", []]]);
  expect(lines("search", "Ctrl+Alt+F")).toHaveLength(2);
});

test("what cannot be read is said, and not left out", () => {
  const section = readSections(text).find((each) => each.group === "search");
  const said = section && linesOf(section, undefined, text).map((line) => line.instead);
  expect(said).toEqual(["shortcuts.justType", "shortcuts.unreadable"]);
});
