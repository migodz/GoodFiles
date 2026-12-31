// What Windows does with items, and when it is offered. The kind decides, so that a menu never
// waits.
import type { SystemAction } from "@goodfiles/contracts";
import type { CommandSpec } from "../../core/feature";
import { laterRun } from "../../core/later";
import {
  areOnly,
  canWrite,
  countSelected,
  isSingle,
  openedFolder,
  selectedEntries,
} from "./selected";

const system = () => import("./system");
const perform = laterRun(async () => (await system()).act);

const isImage = () => {
  const [entry] = countSelected() === 1 ? selectedEntries(1) : [];
  return /\.(iso|img|vhdx?)$/i.test(entry?.name ?? "");
};

/** Command, and when it is offered. The kind decides, so that a menu never waits. */
const ACTIONS: [id: string, action: SystemAction, enabled: () => boolean][] = [
  ["runAsAdmin", "runAsAdministrator", () => isSingle("application")],
  ["runAsUser", "runAsOtherUser", () => isSingle("application")],
  ["pinToStart", "pinToStart", () => isSingle("application")],
  ["pinToTaskbar", "pinToTaskbar", () => isSingle("application")],
  ["installFont", "installFont", () => areOnly("font")],
  ["setAsWallpaper", "setAsWallpaper", () => isSingle("image")],
  [
    "print",
    "print",
    () => areOnly("image", "document", "spreadsheet", "presentation", "pdf", "text"),
  ],
];

type FileCommand = Omit<Extract<CommandSpec, { watch: unknown }>, "watch">;

export const systemCommands: FileCommand[] = [
  ...ACTIONS.map(([id, action, enabled]) => ({
    id: `operations.${id}`,
    enabled,
    run: () => perform(action),
  })),
  {
    id: "operations.mount",
    enabled: isImage,
    run: laterRun(() => system().then((m) => m.mount)),
  },
  {
    id: "operations.openInTerminal",
    enabled: () => openedFolder() !== null && (countSelected() === 0 || isSingle("folder")),
    run: laterRun(() => system().then((m) => m.openTerminal)),
  },
  {
    id: "operations.showTarget",
    enabled: () => isSingle("shortcut"),
    run: laterRun(() => system().then((m) => m.showTarget)),
  },
  {
    id: "operations.changeTarget",
    enabled: () => isSingle("shortcut") && canWrite(),
    run: laterRun(() => system().then((m) => m.changeTarget)),
  },
  {
    id: "operations.showSystemMenu",
    shortcuts: ["Shift+F10"],
    enabled: () => openedFolder() !== null,
    run: laterRun(() => system().then((m) => m.showSystemMenuHere)),
  },
];
