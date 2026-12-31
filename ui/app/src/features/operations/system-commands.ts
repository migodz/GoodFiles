// What Windows does with items, and when it is offered. The kind decides, so that a menu never
// waits.
import type { SystemAction } from "@goodfiles/contracts";
import type { Icon } from "@phosphor-icons/react";
import type { CommandSpec } from "../../core/feature";
import { laterIcons, laterRun } from "../../core/later";
import {
  areOnly,
  type Chosen,
  canWrite,
  chosen,
  countSelected,
  isSingle,
  openedFolder,
  selectedEntries,
} from "./selected";

const icon = laterIcons(() => import("./icons"));

const system = () => import("./system");
const forChosen = (load: () => Promise<(of: Chosen) => unknown>) => laterRun(load, chosen);

const isImage = () => {
  const [entry] = countSelected() === 1 ? selectedEntries(chosen(), 1) : [];
  return /\.(iso|img|vhdx?)$/i.test(entry?.name ?? "");
};

/** Command, its icon, and when it is offered. The kind decides, so that a menu never waits. */
const ACTIONS: [id: string, action: SystemAction, enabled: () => boolean, icon?: Icon][] = [
  ["runAsAdmin", "runAsAdministrator", () => isSingle("application"), icon("ShieldCheck")],
  ["runAsUser", "runAsOtherUser", () => isSingle("application"), icon("UserCircle")],
  ["pinToStart", "pinToStart", () => isSingle("application"), icon("PushPin")],
  ["pinToTaskbar", "pinToTaskbar", () => isSingle("application"), icon("PushPin")],
  ["installFont", "installFont", () => areOnly("font"), icon("TextAa")],
  ["setAsWallpaper", "setAsWallpaper", () => isSingle("image")],
  [
    "print",
    "print",
    () => areOnly("image", "document", "spreadsheet", "presentation", "pdf", "text"),
  ],
];

type FileCommand = Omit<Extract<CommandSpec, { watch: unknown }>, "watch">;

export const systemCommands: FileCommand[] = [
  ...ACTIONS.map(([id, action, enabled, icon]) => ({
    id: `operations.${id}`,
    ...(icon && { icon }),
    enabled,
    run: forChosen(() => system().then((m) => (of) => m.act(of, action))),
  })),
  {
    id: "operations.mount",
    icon: icon("HardDrive"),
    enabled: isImage,
    run: forChosen(() => system().then((m) => m.mount)),
  },
  {
    id: "operations.openInTerminal",
    enabled: () => openedFolder() !== null && (countSelected() === 0 || isSingle("folder")),
    run: forChosen(() => system().then((m) => m.openTerminal)),
  },
  {
    id: "operations.showTarget",
    icon: icon("FolderSimple"),
    enabled: () => isSingle("shortcut"),
    run: forChosen(() => system().then((m) => m.showTarget)),
  },
  {
    id: "operations.changeTarget",
    icon: icon("PencilSimple"),
    enabled: () => isSingle("shortcut") && canWrite(),
    run: forChosen(() => system().then((m) => m.changeTarget)),
  },
  {
    id: "operations.showSystemMenu",
    icon: icon("List"),
    shortcuts: ["Shift+F10"],
    enabled: () => openedFolder() !== null,
    run: forChosen(() => system().then((m) => m.showSystemMenuHere)),
  },
];
