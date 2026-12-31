// What Windows does with items in its own windows, and its complete menu.
import type { MenuCommand, SystemAction } from "@goodfiles/contracts";
import { call } from "../../core/bridge";
import { runCommand } from "../../core/commands";
import { navigate } from "../../core/navigation";
import { notify } from "../../core/notice";
import { useFolder } from "../folder/store";
import { paste, pasteShortcut } from "./actions";
import { hasGoneOn } from "./attention";
import { parentPath } from "./paths";
import { selectWhenListed } from "./perform";
import { placeOfCurrent } from "./place";
import { type Chosen, chosen, selectedEntries, selectedRefs } from "./selected";
import { shortName } from "./short-name";

export const act = async (of: Chosen, action: SystemAction, items = selectedRefs(of)) => {
  await call("shell.performAction", { action, items });
};

/** Mounted drives show their contents. */
export async function mount(of: Chosen): Promise<void> {
  const items = selectedRefs(of);
  const { drive } = await call("shell.performAction", { action: "mount", items });
  if (drive && !hasGoneOn(of.since)) navigate.to({ kind: "folder", path: drive });
}

/** In the folder that is selected, or else in the one on screen. */
export async function openTerminal(of: Chosen): Promise<void> {
  const items = selectedRefs(of);
  if (items.length === 0 && of.folder) items.push({ kind: "path", path: of.folder.path });
  await act(of, "openTerminal", items);
}

/** Goes to where a shortcut leads. */
export async function showTarget(of: Chosen): Promise<void> {
  const [item] = selectedRefs(of);
  if (!item) return;
  const { target } = await call("shell.shortcut", { item });
  if (!target || hasGoneOn(of.since)) return;
  navigate.to({ kind: "folder", path: parentPath(target) });
  selectWhenListed([target]);
}

interface Point {
  x: number;
  y: number;
}

const folderOf = (path: string) => parentPath(path).replace(/\\+$/, "").toLowerCase();

/** Lets a shortcut lead to something else, and keeps everything else about it. */
export async function changeTarget(of: Chosen): Promise<void> {
  const [item] = selectedRefs(of);
  const [entry] = selectedEntries(of, 1);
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

export async function showSystemMenu(of: Chosen, { x, y }: Point): Promise<void> {
  const { listing, selection } = of;
  const folder = of.folder?.path ?? null;
  const items = selectedRefs(of);
  const [only] = items.length === 1 ? selectedEntries(of, 1) : [];
  const into = only?.kind === "folder" ? only : null;
  const { command } = await call("shell.showSystemMenu", { items, folder, x, y });
  // The choice is about what the menu was opened for, and that is not here any more.
  if (!command || useFolder.getState().listing?.id !== listing?.id) return;
  if (useFolder.getState().selection !== selection) useFolder.setState({ selection });
  // Into the folder that the menu was opened for.
  if (command === "paste" && into) await paste(chosen(), into.path);
  else if (command === "pasteShortcut" && into) await pasteShortcut(chosen(), into.path);
  else if (command === "rename" && items.length > 1) runCommand("rename.open");
  else runCommand(CHOSEN[command]);
}

export const showSystemMenuHere = (of: Chosen): Promise<void> =>
  showSystemMenu(of, placeOfCurrent());
