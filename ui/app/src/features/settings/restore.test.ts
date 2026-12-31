import type { ErrorCode } from "@goodfiles/contracts";
import { beforeEach, expect, test } from "vitest";
import { connect, type Transport } from "../../core/bridge";
import { type Feature, installFeatures } from "../../core/feature";
import { useNotices } from "../../core/notice";
import { keysToRestore, restoreDefaults } from "./restore";

const page = (id: string) => [{ id, icon: () => null, order: 1, load: async () => page }];
const features = [
  {
    id: "settings",
    settings: { "settings.theme": "system", "settings.historyDays": 30, "settings.autoUpdate": 1 },
    settingsSections: page("settings.about"),
  },
  {
    id: "shortcuts",
    settings: { "shortcuts.custom": {}, "shortcuts.scheme": "default" },
    settingsSections: page("shortcuts.keyboard"),
  },
  { id: "frame", settings: { "frame.sidebarOpen": true } },
] as unknown as Feature[];

type Answer = { result: unknown } | { error: { code: ErrorCode } };
let asked: { method: string; params: unknown }[];
let answers: Record<string, Answer>;
const paramsOf = (method: string) => asked.find((each) => each.method === method)?.params;
const failsWith = (code: ErrorCode): Answer => ({ error: { code } });

beforeEach(() => {
  installFeatures(features);
  useNotices.setState({ notices: [] });
  asked = [];
  answers = {
    "settings.reset": { result: {} },
    "shell.globalShortcut": { result: { shortcut: null, active: true } },
    "shell.setGlobalShortcut": { result: {} },
    "shell.integration": { result: { defaultFileManager: true, startWithWindows: false } },
    "shell.setIntegration": { result: { defaultFileManager: true, startWithWindows: true } },
    "mcp.status": { result: { enabled: true, connectCommand: "", clients: [] } },
    "mcp.setEnabled": { result: {} },
  };
  let receive: Parameters<Transport["start"]>[0];
  connect({
    start: (to) => {
      receive = to;
    },
    send: ({ id, method, params }) => {
      asked.push({ method, params });
      const answer = answers[method] ?? failsWith("unknownCommand");
      queueMicrotask(() => receive.message({ id, ...answer }));
    },
  });
});

test("names the settings of every page, and never how long the history is kept", () => {
  const keys = keysToRestore();
  expect(keys).toEqual(
    expect.arrayContaining([
      "settings.theme",
      "settings.autoUpdate",
      "folder.density",
      "shortcuts.custom",
      "shortcuts.scheme",
      "ai.enabled",
      "mcp.enabled",
    ]),
  );
  expect(keys).not.toContain("settings.historyDays");
  expect(keys).not.toContain("frame.sidebarOpen");
  expect(new Set(keys).size).toBe(keys.length);
});

test("restores what is not a setting as well, and leaves the default file manager", async () => {
  expect(await restoreDefaults()).toEqual({ shortcutTaken: false, failure: null });
  expect(paramsOf("settings.reset")).toEqual({ keys: keysToRestore() });
  expect(paramsOf("shell.setGlobalShortcut")).toEqual({ shortcut: "Ctrl+Alt+F" });
  expect(paramsOf("shell.setIntegration")).toEqual({
    defaultFileManager: true,
    startWithWindows: true,
  });
  expect(paramsOf("mcp.setEnabled")).toEqual({ enabled: false });
});

test("changes nothing else when the settings cannot be stored", async () => {
  answers["settings.reset"] = failsWith("diskFull");
  await expect(restoreDefaults()).rejects.toThrow("diskFull");
  expect(asked).toHaveLength(1);
});

test("a global shortcut that another application has is no failure", async () => {
  answers["shell.setGlobalShortcut"] = failsWith("alreadyExists");
  expect(await restoreDefaults()).toEqual({ shortcutTaken: true, failure: null });
  expect(paramsOf("mcp.setEnabled")).toEqual({ enabled: false });
});

test("goes on after a failure and tells it, but not what the host does not have", async () => {
  answers["shell.setGlobalShortcut"] = failsWith("accessDenied");
  answers["mcp.status"] = failsWith("unavailable");
  const { failure } = await restoreDefaults();
  expect(failure).toMatchObject({ info: { code: "accessDenied" } });
  expect(paramsOf("shell.setIntegration")).toBeDefined();
  answers["shell.globalShortcut"] = failsWith("unknownCommand");
  answers["shell.integration"] = failsWith("unknownCommand");
  expect(await restoreDefaults()).toEqual({ shortcutTaken: false, failure: null });
});
