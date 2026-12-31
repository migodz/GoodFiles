import type { Integration } from "@goodfiles/contracts";
import { HostError } from "../../core/bridge";
import { shortcutOf } from "../../core/commands";
import type { MockHandlers } from "../../core/mock";
import { startParams } from "../../core/params";

/** Settings of features that may not be there yet, to see the page as a whole. */
const everySetting = {
  "folder.checkboxes": false,
  "folder.chineseSort": "pinyin",
  "folder.columns": ["tags", "modified", "size"],
  "folder.dateFormat": "relative",
  "folder.defaultView": "list",
  "folder.density": "comfortable",
  "folder.folderIcons": "contents",
  "folder.foldersFirst": true,
  "folder.rememberView": true,
  "folder.showExtensions": true,
  "folder.showHidden": false,
  "folder.showSystem": false,
  "folder.singleClick": false,
  "folder.viewByContent": true,
  "frame.lastTab": "closeWindow",
  "frame.textSize": 0,
  "operations.confirmRecycle": false,
  "preview.archives": true,
  "preview.autoplay": "off",
  "preview.code": true,
  "preview.documents": true,
  "preview.fonts": true,
  "preview.images": true,
  "preview.media": true,
  "preview.networkLimit": 100,
  "preview.open": true,
  "preview.openImages": "viewer",
  "preview.quickSize": "centered",
};

let integration: Integration = { defaultFileManager: false, startWithWindows: true };
let globalShortcut: string | null = "Ctrl+Alt+F";
let cache = { bytes: 286 * 1024 ** 2, limitBytes: 1024 ** 3 };
/** Windows and the disk do not answer at once. */
const SLOW = ["windows-slow", "cache-in-use"];
const soon = () =>
  new Promise((done) => setTimeout(done, SLOW.includes(startParams.state ?? "") ? 400 : 40));
const failsWhenFull = () => {
  if (startParams.state === "disk-full") throw new HostError({ code: "diskFull" });
};

let pressed: (() => void) | null = null;
addEventListener(
  "keydown",
  (event) => {
    if (!pressed || startParams.state === "shortcut-taken") return;
    if (shortcutOf(event) !== globalShortcut) return;
    event.preventDefault();
    event.stopImmediatePropagation();
    pressed();
  },
  { capture: true },
);

/** States in which no page is left out. */
const EVERY = ["every-setting", "cache-in-use"];
const STORED = "settings";
const stored = (): Record<string, unknown> => JSON.parse(sessionStorage.getItem(STORED) ?? "{}");

export default {
  "settings.get": () => ({
    values: { ...(EVERY.includes(startParams.state ?? "") && everySetting), ...stored() },
  }),
  // Kept until the tab of the browser is closed, so that a reload works like a new start.
  "settings.set": ({ values }) => {
    failsWhenFull();
    if (startParams.state === "settings-full") throw new HostError({ code: "diskFull" });
    sessionStorage.setItem(STORED, JSON.stringify({ ...stored(), ...values }));
    return {};
  },
  "shell.integration": () => integration,
  "shell.setIntegration": async (wanted) => {
    await soon();
    failsWhenFull();
    integration = wanted;
    return integration;
  },
  "shell.globalShortcut": (_, host) => {
    if (startParams.state === "shortcut-unreadable") throw new HostError({ code: "unavailable" });
    // Like Windows, which keeps the keys to itself.
    pressed = () => host.emit("shell.globalShortcutPressed", {});
    const active = globalShortcut !== "Ctrl+Alt+F" || startParams.state !== "shortcut-taken";
    return { shortcut: globalShortcut, active };
  },
  "shell.setGlobalShortcut": async ({ shortcut }) => {
    await soon();
    failsWhenFull();
    if (startParams.state === "shortcut-not-stored") throw new HostError({ code: "diskFull" });
    const usualTaken = startParams.state === "usual-shortcut-taken";
    if (shortcut === "Ctrl+Alt+G" || (usualTaken && shortcut === "Ctrl+Alt+F")) {
      throw new HostError({ code: "alreadyExists" });
    }
    globalShortcut = shortcut;
    return {};
  },
  "media.cacheInfo": () => cache,
  "media.clearCache": async () => {
    await soon();
    failsWhenFull();
    if (startParams.state === "cache-in-use") {
      cache = { ...cache, bytes: 120 * 1024 ** 2 };
      throw new HostError({ code: "inUse" });
    }
    cache = { ...cache, bytes: 0 };
    return cache;
  },
} satisfies MockHandlers;
