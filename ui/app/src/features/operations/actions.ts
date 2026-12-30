// What the commands for files do.
import type { ItemRef, Operation } from "@goodfiles/contracts";
import { call, HostError } from "../../core/bridge";
import { useEnvironment } from "../../core/environment";
import { navigate } from "../../core/navigation";
import { showNotice } from "../../core/notice";
import { archiveName, freeName, hasSeveralAtTop } from "./new-names";
import { parentPath } from "./paths";
import { attempt, type Outcome, perform, selectCreated } from "./perform";
import { isTaken, openedFolder, selectedEntries, selectedRefs } from "./selected";

/** Asks about names that are taken. */
const ASK = { verify: false, onConflict: null };
const t = (key: string) => useEnvironment.getState().translator.t(key);

export const setClipboard = async (effect: "copy" | "move"): Promise<void> => {
  await call("shell.setClipboard", { items: selectedRefs(), effect });
};

const pathRef = (path: string): ItemRef => ({ kind: "path", path });
const samePath = (a: string, b: string) =>
  a.replace(/\\+$/, "").toLowerCase() === b.replace(/\\+$/, "").toLowerCase();

/** Into the folder on screen, or into one that is selected in it. */
export async function paste(into?: string): Promise<void> {
  const target = into ?? openedFolder()?.path;
  if (!target) return;
  // Not what was reported last: another app can have changed it a moment ago.
  const { paths, effect, version } = await call("shell.clipboard");
  if (paths.length === 0) return;
  const pasted = async (outcome: Outcome) => {
    selectCreated(outcome);
    // Empties the clipboard after "cut", unless something was left behind.
    if (outcome.status.state === "done") await call("shell.finishPaste", { version, effect });
  };
  if (effect === "move") {
    // They are there already.
    if (paths.every((path) => samePath(parentPath(path), target))) return;
    const items = paths.map(pathRef);
    await pasted(await perform({ kind: "move", items, target, options: ASK }));
  } else {
    const items = paths.map(pathRef);
    await pasted(await perform({ kind: "copy", items, target, options: ASK }));
  }
}

export async function pasteShortcut(): Promise<void> {
  const target = openedFolder()?.path;
  const { paths } = await call("shell.clipboard");
  if (!target || paths.length === 0) return;
  const items = paths.map(pathRef);
  selectCreated(await perform({ kind: "createShortcut", items, target }));
}

/** Beside each of them. */
export async function createShortcut(): Promise<void> {
  const target = openedFolder()?.path;
  if (!target) return;
  selectCreated(await perform({ kind: "createShortcut", items: selectedRefs(), target }));
}

export async function transferTo(kind: "copy" | "move"): Promise<void> {
  // What is selected when the question is asked, not when it is answered.
  const items = selectedRefs();
  const { path } = await call("shell.pick", {
    kind: "folder",
    suggestedName: null,
    extensions: [],
  });
  if (path) await perform({ kind, items, target: path, options: ASK });
}

/** Of what is selected, or of the folder itself. */
export async function copyPath(): Promise<void> {
  const paths = selectedEntries().map(({ path }) => path);
  const text = paths.length > 0 ? paths.join("\r\n") : openedFolder()?.path;
  if (!text) return;
  await call("shell.setClipboardText", { text });
  showNotice({ kind: "info", text: "operations.pathCopied" });
}

/** With the next free name, also when the list does not show yet that one is taken. */
async function create(
  name: string,
  isFolder: boolean,
  operation: (name: string) => Operation,
): Promise<void> {
  const refused = new Set<string>();
  const taken = (each: string) => refused.has(each) || isTaken(each);
  let free = freeName(name, isFolder, taken);
  let outcome: Outcome = await attempt(operation(free));
  for (let tries = 0; tries < 50 && isRefused(outcome); tries++) {
    refused.add(free);
    free = freeName(name, isFolder, taken);
    outcome = await attempt(operation(free));
  }
  if (outcome.status.failures.length > 0) fail(outcome);
  selectCreated(outcome);
}

const isRefused = ({ status }: Outcome) => status.failures[0]?.error.code === "alreadyExists";

function fail({ status }: Outcome): void {
  const [first] = status.failures;
  if (first && status.state !== "cancelled") throw new HostError(first.error);
}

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

/** Beside what is selected. The host chooses another name when this one is taken. */
export async function compress(): Promise<void> {
  const folder = openedFolder()?.path;
  if (!folder) return;
  const items = selectedRefs();
  const named = selectedEntries(2).map(({ name, kind }) => ({ name, isFolder: kind === "folder" }));
  const archive = `${folder.replace(/\\$/, "")}\\${archiveName(named, folder)}`;
  selectCreated(
    await perform({ kind: "compress", items, archive, level: "normal", password: null }),
  );
}

/** Each archive for itself: into a new folder, when it would leave several items lying about. */
export async function extractHere(): Promise<void> {
  const target = openedFolder()?.path;
  if (!target) return;
  const archives = selectedRefs();
  const several = await Promise.all(archives.map(leavesSeveral));
  const groups = [true, false].map((ownFolder) => ({
    ownFolder,
    archives: archives.filter((_, i) => several[i] === ownFolder),
  }));
  for (const group of groups) {
    if (group.archives.length === 0) continue;
    selectCreated(
      await perform({
        kind: "extract",
        ...group,
        target,
        entries: [],
        onConflict: "keepBoth",
        password: null,
      }),
    );
  }
}

async function leavesSeveral(item: ItemRef): Promise<boolean> {
  const preview = await call("media.preview", { item }).catch(() => null);
  if (preview?.kind !== "archive" || preview.truncated) return true;
  return hasSeveralAtTop(preview.entries.map(({ path }) => path));
}

export async function share(): Promise<void> {
  await call("shell.share", { items: selectedRefs() });
}
