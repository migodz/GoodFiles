import { beforeEach, expect, test, vi } from "vitest";
import { shortcutsOf } from "../../core/commands";
import { type CommandSpec, installFeatures } from "../../core/feature";
import { useSettings } from "../../core/settings";

const stored = vi.hoisted(() => vi.fn(async () => ({})));
vi.mock("../../core/bridge", async (original) => ({
  ...(await original<typeof import("../../core/bridge")>()),
  call: stored,
}));

const { assign, chooseScheme, currentScheme, hasCustom, release, restoreAll, sharing } =
  await import("./scheme");

const make = (id: string, group: CommandSpec["group"], ...shortcuts: string[]): CommandSpec => ({
  id,
  ...(group && { group }),
  shortcuts,
  run: () => {},
});
const find = make("search.open", "search", "Ctrl+K", "Ctrl+F", "F3");
const refresh = make("folder.refresh", "navigation", "F5");
const clear = make("folder.clearSelection", "files", "Esc");
const stop = make("folder.stop", "files", "Esc");
const menu = make("folder.sortByName", "view");
const turn = make("viewer.rotate", "viewer", "Ctrl+R");
const save = make("image-edit.save", "editor", "Ctrl+S");

const setting = (key: string) => useSettings.getState()[`shortcuts.${key}`];
const ids = (found: readonly CommandSpec[]) => found.map(({ id }) => id);

beforeEach(() => {
  installFeatures([{ id: "test", commands: [find, refresh, clear, stop, menu, turn, save] }]);
  useSettings.setState({ "shortcuts.custom": {}, "shortcuts.scheme": "default" }, true);
  stored.mockClear();
});

test("a shortcut clashes only where both commands work", () => {
  expect(ids(sharing("F5", find))).toEqual(["folder.refresh"]);
  expect(ids(sharing("Ctrl+K", menu))).toEqual(["search.open"]);
  expect(ids(sharing("Ctrl+R", find))).toEqual([]);
  expect(ids(sharing("Ctrl+K", turn))).toEqual([]);
  expect(ids(sharing("Ctrl+S", turn))).toEqual([]);
  expect(ids(sharing("Ctrl+K", find))).toEqual([]);
});

test("what two commands share by default is no clash", async () => {
  expect(sharing("Esc", clear)).toEqual([]);
  expect(ids(sharing("Esc", refresh))).toEqual(["folder.clearSelection", "folder.stop"]);
});

test("the search from everywhere clashes with all but the search itself", () => {
  expect(ids(sharing("Ctrl+R", null))).toEqual(["viewer.rotate"]);
  expect(ids(sharing("Ctrl+K", null))).toEqual([]);
});

test("a change is in use at once, and only what differs is stored", async () => {
  await assign(refresh, ["Ctrl+R"]);
  expect(shortcutsOf(refresh)).toEqual(["Ctrl+R"]);
  expect(setting("custom")).toEqual({ "folder.refresh": ["Ctrl+R"] });
  expect(currentScheme()).toBe("custom");
  await assign(refresh, ["F5"]);
  expect(setting("custom")).toEqual({});
  expect(setting("scheme")).toBe("default");
});

test("the other command loses only what it would share", async () => {
  await assign(refresh, ["Ctrl+F"]);
  expect(shortcutsOf(find)).toEqual(["Ctrl+K", "F3"]);
  await assign(menu, ["Ctrl+F"]);
  expect(shortcutsOf(refresh)).toEqual([]);
  await release("F3", null);
  // The search from everywhere opens the same.
  expect(shortcutsOf(find)).toEqual(["Ctrl+K", "F3"]);
});

test("the default scheme keeps the changes for later", async () => {
  await assign(refresh, []);
  await chooseScheme("default");
  expect(shortcutsOf(refresh)).toEqual(["F5"]);
  expect(hasCustom()).toBe(true);
  // A further change is one to the own scheme, with what it has already.
  await assign(menu, ["Ctrl+M"]);
  expect(currentScheme()).toBe("custom");
  expect(shortcutsOf(refresh)).toEqual([]);
  await restoreAll();
  expect(hasCustom()).toBe(false);
  expect(shortcutsOf(menu)).toEqual([]);
  expect(shortcutsOf(refresh)).toEqual(["F5"]);
});

test.each([
  null,
  "Ctrl+K",
  7,
  ["Ctrl+K"],
  { "folder.refresh": "F6" },
  { "folder.refresh": [6, null] },
  { "folder.refresh": [""] },
  { "folder.refresh": null },
])("shortcuts stored as %j do no harm", (custom) => {
  useSettings.setState({ "shortcuts.custom": custom, "shortcuts.scheme": "custom" });
  expect(shortcutsOf(refresh)).toEqual(["F5"]);
  expect(currentScheme()).toBe("default");
  expect(sharing("F5", find)).toHaveLength(1);
});

test("shortcuts of a feature that is not there are kept", async () => {
  useSettings.setState({ "shortcuts.custom": { "ai.open": ["F9"] }, "shortcuts.scheme": "custom" });
  await assign(refresh, ["F6"]);
  expect(setting("custom")).toEqual({ "ai.open": ["F9"], "folder.refresh": ["F6"] });
});
