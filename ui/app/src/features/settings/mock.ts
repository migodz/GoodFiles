import type { Integration } from "@goodfiles/contracts";
import { HostError } from "../../core/bridge";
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
const soon = () => new Promise((done) => setTimeout(done, 40));
const failsWhenFull = () => {
  if (startParams.state === "disk-full") throw new HostError({ code: "diskFull" });
};

const STORED = "settings";
const stored = (): Record<string, unknown> => JSON.parse(sessionStorage.getItem(STORED) ?? "{}");

export default {
  "settings.get": () => ({
    values: { ...(startParams.state === "every-setting" && everySetting), ...stored() },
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
  "shell.globalShortcut": () => ({
    shortcut: globalShortcut,
    active: globalShortcut !== "Ctrl+Alt+F" || startParams.state !== "shortcut-taken",
  }),
  "shell.setGlobalShortcut": async ({ shortcut }) => {
    await soon();
    failsWhenFull();
    if (shortcut === "Ctrl+Alt+G") throw new HostError({ code: "alreadyExists" });
    globalShortcut = shortcut;
    return {};
  },
  "media.cacheInfo": () => cache,
  "media.clearCache": async () => {
    await soon();
    failsWhenFull();
    cache = { ...cache, bytes: 0 };
    return cache;
  },
} satisfies MockHandlers;
