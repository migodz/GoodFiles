// What Windows does with items in its own windows, and its complete menu.
import type { ItemRef, MenuCommand, SystemAction } from "@goodfiles/contracts";
import { call } from "../../core/bridge";
import { runCommand } from "../../core/commands";
import { navigate } from "../../core/navigation";
import { notify } from "../../core/notice";
import { useFolder } from "../folder/store";
import { paste, pasteShortcut } from "./actions";
import { hasGoneOn, moment } from "./attention";
import { parentPath } from "./paths";
import { selectWhenListed } from "./perform";
import { placeOfCurrent } from "./place";
import { isSingle, openedFolder, selectedEntries, selectedRefs } from "./selected";
import { shortName } from "./short-name";

const folderRef = (): ItemRef[] => {
  const path = openedFolder()?.path;
  return path ? [{ kind: "path", path }] : [];
};

export const act = async (action: SystemAction, items = selectedRefs()) => {
  await call("shell.performAction", { action, items });
};

/** Mounted drives show their contents. */
export async function mount(): Promise<void> {
  const since = moment();
  const { drive } = await call("shell.performAction", { action: "mount", items: selectedRefs() });
  if (drive && !hasGoneOn(since)) navigate.to({ kind: "folder", path: drive });
}

/** In the folder that is selected, or else in the one on screen. */
export const openTerminal = () =>
  act("openTerminal", isSingle("folder") ? selectedRefs() : folderRef());

/** Goes to where a shortcut leads. */
export async function showTarget(): Promise<void> {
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
export async function changeTarget(): Promise<void> {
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
  notify({ kind: "success", text: "operations.targetChanged", values });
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
  const [into] = isSingle("folder") ? selectedEntries(1) : [];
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

export const showSystemMenuHere = (): Promise<void> => showSystemMenu(placeOfCurrent());
