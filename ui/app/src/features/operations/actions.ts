// What the commands for files do.
import type { ItemRef, Operation } from "@goodfiles/contracts";
import { call } from "../../core/bridge";
import { useEnvironment } from "../../core/environment";
import { navigate } from "../../core/navigation";
import { notify } from "../../core/notice";
import { useSettings } from "../../core/settings";
import { moment } from "./attention";
import { startRename } from "./naming/store";
import { freeName } from "./new-names";
import { parentPath } from "./paths";
import { attempt, type Outcome, perform, selectCreated, tell } from "./perform";
import {
  isTaken,
  openedFolder,
  selectedEntries,
  selectedItems,
  selectedPaths,
  selectedRefs,
} from "./selected";

/** Asks about names that are taken. */
const options = () => ({
  verify: useSettings.getState()["settings.verifyCopies"] === true,
  onConflict: null,
});
const t = (key: string) => useEnvironment.getState().translator.t(key);

export const setClipboard = async (effect: "copy" | "move"): Promise<void> => {
  await call("shell.setClipboard", { items: selectedRefs(), effect });
};

const pathRef = (path: string): ItemRef => ({ kind: "path", path });
const samePath = (a: string, b: string) =>
  a.replace(/\\+$/, "").toLowerCase() === b.replace(/\\+$/, "").toLowerCase();

/** `ClipboardFiles::version` of what was cut and is being moved. */
let moving: number | null = null;

/** Into the folder on screen, or into one that is selected in it. */
export async function paste(into?: string): Promise<void> {
  const target = into ?? openedFolder()?.path;
  if (!target) return;
  const since = moment();
  // Not what was reported last: another app can have changed it a moment ago.
  const { paths, effect, version } = await call("shell.clipboard");
  if (paths.length === 0) return;
  const pasted = async (outcome: Outcome) => {
    selectCreated(outcome);
    // Empties the clipboard after "cut", unless something was left behind.
    const { state, skippedItems } = outcome.status;
    if (state === "done" && skippedItems === 0)
      await call("shell.finishPaste", { version, effect });
  };
  if (effect === "move") {
    // They are there already.
    if (paths.every((path) => samePath(parentPath(path), target))) return;
    // They are on their way, and cannot be moved twice.
    if (moving === version) {
      notify({ kind: "info", text: "operations.stillMoving" });
      return;
    }
    moving = version;
    const items = paths.map(pathRef);
    try {
      await pasted(await perform({ kind: "move", items, target, options: options() }, since));
    } finally {
      moving = null;
    }
  } else {
    const items = paths.map(pathRef);
    await pasted(await perform({ kind: "copy", items, target, options: options() }, since));
  }
}

export async function pasteShortcut(into?: string): Promise<void> {
  const target = into ?? openedFolder()?.path;
  const since = moment();
  const { paths } = await call("shell.clipboard");
  if (!target || paths.length === 0) return;
  const items = paths.map(pathRef);
  selectCreated(await perform({ kind: "createShortcut", items, target }, since));
}

/** Beside each of them. */
export async function createShortcut(): Promise<void> {
  const since = moment();
  const items = selectedRefs();
  const [first] = await selectedItems(1);
  if (!first) return;
  const target = parentPath(first.path);
  selectCreated(await perform({ kind: "createShortcut", items, target }, since));
}

export async function transferTo(kind: "copy" | "move"): Promise<void> {
  // What is selected when the question is asked, not when it is answered.
  const items = selectedRefs();
  const { path } = await call("shell.pick", {
    kind: "folder",
    suggestedName: null,
    extensions: [],
  });
  if (path) await perform({ kind, items, target: path, options: options() });
}

/** Of what is selected, or of the folder itself. */
export async function copyPath(): Promise<void> {
  const paths = await selectedPaths();
  const text = paths.length > 0 ? paths.join("\r\n") : openedFolder()?.path;
  if (!text) return;
  await call("shell.setClipboardText", { text });
  notify({ kind: "info", text: "operations.pathCopied" });
}

/** With the next free name, also when the list does not show yet that one is taken. */
async function create(
  name: string,
  isFolder: boolean,
  operation: (name: string) => Operation,
): Promise<void> {
  const since = moment();
  const refused = new Set<string>();
  const taken = (each: string) => refused.has(each) || isTaken(each);
  let free = freeName(name, isFolder, taken);
  let outcome: Outcome = await attempt(operation(free), { since });
  for (let tries = 0; tries < 50 && isRefused(outcome); tries++) {
    refused.add(free);
    free = freeName(name, isFolder, taken);
    outcome = await attempt(operation(free), { since });
  }
  tell(operation(free), outcome);
  // Its name is the next thing to say.
  selectCreated(outcome, ([id]) => startRename(id));
}

const isRefused = ({ status }: Outcome) => status.failures[0]?.error.code === "alreadyExists";

/** Puts what is selected into it, on request. */
export async function newFolder(withSelected = false): Promise<void> {
  const parent = openedFolder()?.path;
  if (!parent) return;
  const items = withSelected ? selectedRefs() : [];
  await create(t("operations.newFolderName"), true, (name) => ({
    kind: "createFolder",
    parent,
    name,
    items,
    copy: false,
  }));
}

export async function newFile(name: string, template: string | null = null): Promise<void> {
  const parent = openedFolder()?.path;
  if (!parent) return;
  await create(name, false, (free) => ({ kind: "createFile", parent, name: free, template }));
}

export async function newFromClipboard(): Promise<void> {
  const parent = openedFolder()?.path;
  if (!parent) return;
  selectCreated(await perform({ kind: "createFromClipboard", parent, name: null }));
}

export async function open(): Promise<void> {
  const entries = selectedEntries();
  const folders = entries.filter(({ kind }) => kind === "folder");
  const files = selectedRefs().filter((_, i) => entries[i]?.kind !== "folder");
  if (files.length > 0) await call("shell.open", { items: files, app: null });
  const [first] = folders;
  if (first && entries.length === 1) navigate.to({ kind: "folder", path: first.path });
  else openInTabs();
}

export function openInTabs(): void {
  for (const { kind, path } of selectedEntries()) {
    if (kind === "folder") navigate.openTab({ kind: "folder", path });
  }
}

export async function openInWindow(): Promise<void> {
  const [folder] = selectedEntries();
  if (folder) await call("app.openWindow", { path: folder.path });
}

export async function share(): Promise<void> {
  await call("shell.share", { items: selectedRefs() });
}
