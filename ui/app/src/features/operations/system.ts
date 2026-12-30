// What Windows does with items in its own windows, and its complete menu.
import type { FileKind, ItemRef, MenuCommand, SystemAction } from "@goodfiles/contracts";
import {
  FolderSimple,
  HardDrive,
  type Icon,
  List,
  PencilSimple,
  PushPin,
  ShieldCheck,
  TextAa,
  UserCircle,
} from "@phosphor-icons/react";
import { call } from "../../core/bridge";
import { runCommand } from "../../core/commands";
import type { CommandSpec } from "../../core/feature";
import { navigate } from "../../core/navigation";
import { showNotice } from "../../core/notice";
import { useFolder } from "../folder/store";
import { paste, pasteShortcut } from "./actions";
import { hasGoneOn, moment } from "./attention";
import { parentPath } from "./paths";
import { selectWhenListed } from "./perform";
import { placeOfCurrent } from "./place";
import {
  canWrite,
  countSelected,
  openedFolder,
  selectedEntries,
  selectedKinds,
  selectedRefs,
} from "./selected";
import { shortName } from "./short-name";

const only = (...kinds: FileKind[]) => {
  const found = selectedKinds();
  return found.size > 0 && [...found].every((kind) => kinds.includes(kind));
};
const single = (...kinds: FileKind[]) => countSelected() === 1 && only(...kinds);
const isImage = () => {
  const [entry] = countSelected() === 1 ? selectedEntries(1) : [];
  return /\.(iso|img|vhdx?)$/i.test(entry?.name ?? "");
};

const folderRef = (): ItemRef[] => {
  const path = openedFolder()?.path;
  return path ? [{ kind: "path", path }] : [];
};

const act = (action: SystemAction, items = selectedRefs()) =>
  call("shell.performAction", { action, items });

/** Command, its icon, and when it is offered. The kind decides, so that a menu never waits. */
const ACTIONS: [id: string, action: SystemAction, enabled: () => boolean, icon?: Icon][] = [
  ["runAsAdmin", "runAsAdministrator", () => single("application"), ShieldCheck],
  ["runAsUser", "runAsOtherUser", () => single("application"), UserCircle],
  ["pinToStart", "pinToStart", () => single("application"), PushPin],
  ["pinToTaskbar", "pinToTaskbar", () => single("application"), PushPin],
  ["installFont", "installFont", () => only("font"), TextAa],
  ["setAsWallpaper", "setAsWallpaper", () => single("image")],
  ["print", "print", () => only("image", "document", "spreadsheet", "presentation", "pdf", "text")],
];

/** Mounted drives show their contents. */
async function mount(): Promise<void> {
  const since = moment();
  const { drive } = await act("mount");
  if (drive && !hasGoneOn(since)) navigate.to({ kind: "folder", path: drive });
}

/** In the folder that is selected, or else in the one on screen. */
const openTerminal = () => act("openTerminal", single("folder") ? selectedRefs() : folderRef());

/** Goes to where a shortcut leads. */
async function showTarget(): Promise<void> {
  const since = moment();
  const [item] = selectedRefs();
  if (!item) return;
  const { target } = await call("shell.shortcut", { item });
  if (!target || hasGoneOn(since)) return;
  navigate.to({ kind: "folder", path: parentPath(target) });
  selectWhenListed([target]);
}

const folderOf = (path: string) => parentPath(path).replace(/\\+$/, "").toLowerCase();

/** Lets a shortcut lead to something else, and keeps everything else about it. */
async function changeTarget(): Promise<void> {
  const [item] = selectedRefs();
  const [entry] = selectedEntries(1);
  if (!item || !entry) return;
  const shortcut = await call("shell.shortcut", { item });
  const { items } = await call("browse.itemDetails", { paths: [shortcut.target] });
  const { path: target } = await call("shell.pick", {
    kind: items[0]?.kind === "folder" ? "folder" : "file",
    suggestedName: null,
    extensions: [],
  });
  if (!target) return;
  // A place that was chosen on purpose stays.
  const follows = shortcut.startIn.replace(/\\+$/, "").toLowerCase() === folderOf(shortcut.target);
  const startIn = follows ? parentPath(target) : shortcut.startIn;
  await call("shell.setShortcut", { item, shortcut: { ...shortcut, target, startIn } });
  const values = {
    name: shortName(entry.name),
    target: shortName(target.slice(target.lastIndexOf("\\") + 1) || target),
  };
  showNotice({ kind: "success", text: "operations.targetChanged", values });
}

/** What GoodFiles does itself when it is chosen in the menu of Windows. */
const CHOSEN: Record<MenuCommand, string> = {
  open: "operations.open",
  cut: "operations.cut",
  copy: "operations.copy",
  paste: "operations.paste",
  pasteShortcut: "operations.pasteShortcut",
  createShortcut: "operations.createShortcut",
  delete: "operations.recycle",
  rename: "operations.rename",
  properties: "properties.open",
};

export async function showSystemMenu({ x, y }: { x: number; y: number }): Promise<void> {
  const folder = openedFolder()?.path ?? null;
  const items = selectedRefs();
  const [into] = single("folder") ? selectedEntries(1) : [];
  const { listing, selection } = useFolder.getState();
  const { command } = await call("shell.showSystemMenu", { items, folder, x, y });
  // The choice is about what the menu was opened for, and that is not here any more.
  if (!command || useFolder.getState().listing?.id !== listing?.id) return;
  if (useFolder.getState().selection !== selection) useFolder.setState({ selection });
  // Into the folder that the menu was opened for.
  if (command === "paste" && into) await paste(into.path);
  else if (command === "pasteShortcut" && into) await pasteShortcut(into.path);
  else if (command === "rename" && items.length > 1) runCommand("rename.open");
  else runCommand(CHOSEN[command]);
}

type FileCommand = Omit<Extract<CommandSpec, { watch: unknown }>, "watch">;

export const systemCommands: FileCommand[] = [
  ...ACTIONS.map(([id, action, enabled, icon]) => ({
    id: `operations.${id}`,
    ...(icon && { icon }),
    enabled,
    run: async () => {
      await act(action);
    },
  })),
  { id: "operations.mount", icon: HardDrive, enabled: isImage, run: mount },
  {
    id: "operations.openInTerminal",
    enabled: () => openedFolder() !== null && (countSelected() === 0 || single("folder")),
    run: async () => {
      await openTerminal();
    },
  },
  {
    id: "operations.showTarget",
    icon: FolderSimple,
    enabled: () => single("shortcut"),
    run: showTarget,
  },
  {
    id: "operations.changeTarget",
    icon: PencilSimple,
    enabled: () => single("shortcut") && canWrite(),
    run: changeTarget,
  },
  {
    id: "operations.showSystemMenu",
    icon: List,
    shortcuts: ["Shift+F10"],
    enabled: () => openedFolder() !== null,
    run: () => showSystemMenu(placeOfCurrent()),
  },
];
