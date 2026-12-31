import { beforeEach, expect, test, vi } from "vitest";
import type { HostError } from "../../core/bridge";
import { assignedOf } from "../../core/commands";
import { type CommandSpec, installFeatures } from "../../core/feature";
import { useGlobalShortcut } from "../../core/global-shortcut";
import { useNotices } from "../../core/notice";
import { useSettings } from "../../core/settings";

/** What the host keeps, and what it says to the next requests. */
const host = vi.hoisted(() => ({
  global: null as string | null,
  settings: {} as Record<string, unknown>,
  calls: [] as string[],
  /** By command: the errors of the next requests, and "" for one that succeeds. */
  fails: {} as Record<string, string[]>,
}));
vi.mock("../../core/bridge", async (original) => {
  const bridge = await original<typeof import("../../core/bridge")>();
  type Params = { shortcut: string | null; values: Record<string, unknown> };
  return {
    ...bridge,
    call: async (method: string, params: Params) => {
      host.calls.push(method);
      const code = host.fails[method]?.shift();
      if (code) throw new bridge.HostError({ code } as HostError["info"]);
      if (method === "shell.globalShortcut") return { shortcut: host.global, active: true };
      if (method === "shell.setGlobalShortcut") host.global = params.shortcut;
      if (method === "settings.set") Object.assign(host.settings, params.values);
      return {};
    },
  };
});

const scheme = await import("./scheme");
const { assign, assignGlobal, chooseScheme, currentScheme, hasCustom, restoreAll } = scheme;
const { fixedTo, sharing } = scheme;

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
const everywhere = make("search.all", "search", "Ctrl+Enter");
const commands = [find, refresh, clear, stop, menu, turn, save, everywhere];
const keys = [
  { id: "folder.open", group: "files", shortcuts: ["Enter"], also: ["Ctrl+Enter"] },
  { id: "folder.filter", group: "search" },
] as const;

const custom = () => useSettings.getState()["shortcuts.custom"];
const ids = (found: readonly CommandSpec[]) => found.map(({ id }) => id);
const notices = () =>
  useNotices.getState().notices.flatMap(({ text, leaving }) => (leaving ? [] : [text]));
/** Nothing that people see may differ from what is kept. */
function expectAgreement() {
  expect(custom()).toEqual(host.settings["shortcuts.custom"]);
  expect(useSettings.getState()["shortcuts.scheme"]).toBe(host.settings["shortcuts.scheme"]);
  expect(useGlobalShortcut.getState().shortcut).toBe(host.global);
}

beforeEach(() => {
  installFeatures([{ id: "test", commands, keys }]);
  host.settings = { "shortcuts.custom": {}, "shortcuts.scheme": "default" };
  host.global = "Ctrl+Alt+F";
  host.calls = [];
  host.fails = {};
  useSettings.setState({ ...host.settings }, true);
  useGlobalShortcut.setState({ shortcut: host.global, refused: false });
  useNotices.setState({ notices: [] });
});

test("a shortcut clashes only where both commands work", () => {
  expect(ids(sharing("F5", find))).toEqual(["folder.refresh"]);
  expect(ids(sharing("Ctrl+K", menu))).toEqual(["search.open"]);
  expect(ids(sharing("Ctrl+R", find))).toEqual([]);
  expect(ids(sharing("Ctrl+K", turn))).toEqual([]);
  expect(ids(sharing("Ctrl+S", turn))).toEqual([]);
  expect(ids(sharing("Ctrl+K", find))).toEqual([]);
});

test("what two commands share by default is no clash", () => {
  expect(sharing("Esc", clear)).toEqual([]);
  expect(ids(sharing("Esc", refresh))).toEqual(["folder.clearSelection", "folder.stop"]);
});

test("the search from everywhere clashes with every command", () => {
  expect(ids(sharing("Ctrl+R", null))).toEqual(["viewer.rotate"]);
  expect(ids(sharing("Ctrl+K", null))).toEqual(["search.open"]);
});

test("keys that a feature handles itself cannot be had where it works", () => {
  expect(fixedTo("Enter", refresh)?.id).toBe("folder.open");
  expect(fixedTo("Ctrl+Enter", refresh)?.id).toBe("folder.open");
  expect(fixedTo("Ctrl+Enter", null)?.id).toBe("folder.open");
  expect(fixedTo("Ctrl+Enter", turn)).toBeUndefined();
  // It has this one by default.
  expect(fixedTo("Ctrl+Enter", everywhere)).toBeUndefined();
  expect(fixedTo("F9", refresh)).toBeUndefined();
});

test("a change is in use at once, and only what differs is stored", async () => {
  await assign(refresh, ["Ctrl+M"]);
  expect(assignedOf(refresh)).toEqual(["Ctrl+M"]);
  expect(custom()).toEqual({ "folder.refresh": ["Ctrl+M"] });
  expect(currentScheme()).toBe("custom");
  expect(host.calls).toEqual(["settings.set"]);
  await assign(refresh, ["F5"]);
  expect(custom()).toEqual({});
  expect(currentScheme()).toBe("default");
  expectAgreement();
});

test("the other commands lose only what they would share", async () => {
  await assign(refresh, ["Ctrl+F"]);
  expect(assignedOf(find)).toEqual(["Ctrl+K", "F3"]);
  await assign(menu, ["Ctrl+F", "Ctrl+K"]);
  expect(assignedOf(refresh)).toEqual([]);
  expect(assignedOf(find)).toEqual(["F3"]);
});

test("what works everywhere and a command never have the same", async () => {
  await assignGlobal("Ctrl+K");
  expect(assignedOf(find)).toEqual(["Ctrl+F", "F3"]);
  expectAgreement();
  await assign(refresh, ["Ctrl+K"]);
  expect(host.global).toBeNull();
  expect(assignedOf(refresh)).toEqual(["Ctrl+K"]);
  expectAgreement();
});

test("a change starts from the shortcuts in use, and what was kept can return", async () => {
  await assign(refresh, ["Ctrl+Alt+J"]);
  await assign(find, []);
  const kept = custom();
  await chooseScheme("default");
  expect(hasCustom()).toBe(true);
  expect(ids(sharing("Ctrl+Alt+J", menu))).toEqual([]);
  expect(ids(sharing("F5", menu))).toEqual(["folder.refresh"]);
  // As it is already: nothing to replace.
  await assign(refresh, ["F5"]);
  expect(custom()).toEqual(kept);
  expect(notices()).toEqual([]);
  await assign(menu, ["Ctrl+Alt+F"]);
  expect(custom()).toEqual({ "folder.sortByName": ["Ctrl+Alt+F"] });
  expect(host.global).toBeNull();
  expect(notices()).toEqual(["shortcuts.replaced"]);
  await useNotices.getState().notices.at(-1)?.action?.run();
  expect(custom()).toEqual(kept);
  expect(currentScheme()).toBe("default");
  expect(host.global).toBe("Ctrl+Alt+F");
  expectAgreement();
});

test("after a further change, what was replaced earlier does not return", async () => {
  await assign(refresh, ["F9"]);
  await chooseScheme("default");
  await assign(menu, ["F8"]);
  await assign(menu, ["F7"]);
  expect(notices()).toEqual([]);
});

test("the search from everywhere leaves the scheme alone unless a command loses", async () => {
  await assign(refresh, ["Ctrl+Alt+J"]);
  await chooseScheme("default");
  const kept = custom();
  await assignGlobal("Ctrl+Alt+J");
  expect(custom()).toEqual(kept);
  expect(currentScheme()).toBe("default");
  await assignGlobal("Ctrl+R");
  expect(custom()).toEqual({ "viewer.rotate": [] });
  expect(notices()).toEqual(["shortcuts.replaced"]);
  expectAgreement();
});

test("without the settings, the search from everywhere is not touched", async () => {
  host.fails["settings.set"] = ["diskFull", "diskFull", "diskFull"];
  await assign(refresh, ["Ctrl+Alt+F"]);
  await assignGlobal("Ctrl+R");
  await restoreAll();
  expect(host.calls).toEqual(["settings.set", "settings.set", "settings.set"]);
  expect(notices()).toEqual(["notice.settingNotSaved"]);
  expectAgreement();
});

test.each([
  ["a command takes it", () => assign(refresh, ["Ctrl+Alt+F"])],
  ["it takes from a command", () => assignGlobal("Ctrl+R")],
])("without the search from everywhere, the settings return when %s", async (_, change) => {
  await assign(menu, ["F9"]);
  await chooseScheme("default");
  const kept = custom();
  host.fails["shell.setGlobalShortcut"] = ["diskFull"];
  await change();
  expect(custom()).toEqual(kept);
  expect(currentScheme()).toBe("default");
  expect(notices()).toEqual(["notice.settingNotSaved"]);
  expectAgreement();
});

test("one that another application has is refused, and no command loses its own", async () => {
  host.fails["shell.setGlobalShortcut"] = ["alreadyExists"];
  expect(await assignGlobal("Ctrl+R")).toBe(false);
  expect(assignedOf(turn)).toEqual(["Ctrl+R"]);
  expect(notices()).toEqual([]);
  expectAgreement();
});

test("when not even the way back works, nothing is said to have returned", async () => {
  host.fails["shell.setGlobalShortcut"] = ["diskFull"];
  host.fails["settings.set"] = ["", "diskFull"];
  await assign(refresh, ["Ctrl+Alt+F"]);
  expect(notices()).toEqual(["shortcuts.notRestored"]);
  expectAgreement();
});

test("restoring deletes all changes, also those that are only kept", async () => {
  await assign(refresh, []);
  await assignGlobal("F9");
  await chooseScheme("default");
  await restoreAll();
  expect(hasCustom()).toBe(false);
  expect(assignedOf(refresh)).toEqual(["F5"]);
  expect(host.global).toBe("Ctrl+Alt+F");
  expect(notices()).toEqual([]);
  expectAgreement();
});

test("the commands are restored although another application has the usual one", async () => {
  await assign(refresh, ["F9"]);
  await assignGlobal("Ctrl+M");
  host.fails["shell.setGlobalShortcut"] = ["alreadyExists"];
  await restoreAll();
  expect(assignedOf(refresh)).toEqual(["F5"]);
  expect(useGlobalShortcut.getState()).toMatchObject({ shortcut: "Ctrl+M", refused: true });
  expectAgreement();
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
])("shortcuts stored as %j do no harm", (stored) => {
  useSettings.setState({ "shortcuts.custom": stored, "shortcuts.scheme": "custom" });
  expect(assignedOf(refresh)).toEqual(["F5"]);
  expect(currentScheme()).toBe("default");
  expect(sharing("F5", find)).toHaveLength(1);
});

test("shortcuts of a feature that is not there are kept", async () => {
  useSettings.setState({ "shortcuts.custom": { "ai.open": ["F9"] }, "shortcuts.scheme": "custom" });
  await assign(refresh, ["F6"]);
  expect(custom()).toEqual({ "ai.open": ["F9"], "folder.refresh": ["F6"] });
});
