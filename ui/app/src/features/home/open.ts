// What can be done with files and folders that stand on a page outside of their own folder.
import { call } from "../../core/bridge";
import { folderName, navigate, useNavigation } from "../../core/navigation";
import { showNotice } from "../../core/notice";
import { parentFolder } from "../command-bar/place-text";
import { select, useFolder } from "../folder/store";
import { announce } from "./announcer";
import { pathKey } from "./paths";

export interface Item {
  path: string;
  folder: boolean;
}

/** The tab on screen stays. */
export function openInNewTab(path: string): void {
  const { active } = useNavigation.getState();
  navigate.openTab({ kind: "folder", path });
  navigate.activate(active);
}

/** Files open in their applications. A single folder opens here, several in tabs of their own. */
export async function openItems(items: readonly Item[]): Promise<void> {
  const folders = items.filter(({ folder }) => folder).map(({ path }) => path);
  const files = items.filter(({ folder }) => !folder).map(({ path }) => path);
  const [only] = folders;
  if (only !== undefined && items.length === 1) return navigate.to({ kind: "folder", path: only });
  // Each one opens beside the tab on screen, so the last one comes first.
  for (const path of folders.toReversed()) openInNewTab(path);
  if (files.length === 0) return;
  await call("shell.open", { items: files.map((path) => ({ kind: "path", path })), app: null });
  // Only a note for later. The files are open.
  call("library.recordOpened", { paths: files }).catch(() => undefined);
}

let looking = () => {};

/** Opens the folder that a file is in, and selects the file as soon as it is read. */
export function openLocation(path: string): void {
  const parent = parentFolder(path);
  if (parent === null) return;
  const name = folderName(path);
  looking();
  navigate.to({ kind: "folder", path: parent });
  let begun = false;
  const look = () => {
    const { path: shown, opened, listing, selection, error } = useFolder.getState();
    if (!opened || shown === null || pathKey(shown) !== pathKey(parent)) {
      // Someone went on to another place meanwhile.
      if (begun) looking();
      return;
    }
    begun = true;
    const [id] = listing?.find(new Set([name])) ?? [];
    if (id !== undefined || selection.size > 0 || listing?.complete || error) looking();
    if (id !== undefined && listing && selection.size === 0)
      select(listing.rowOf(id), "only", true);
  };
  looking = useFolder.subscribe(look);
}

/** Removes only the records. The files stay where they are. */
export async function forget(paths: readonly string[]): Promise<void> {
  const { forgotten } = await call("library.forgetRecent", { paths: [...paths] });
  const count = paths.length;
  const restore = async () => {
    if (forgotten === null) return;
    await call("library.restoreRecent", { forgotten });
    announce("home.restored", { count });
  };
  showNotice({
    kind: "success",
    text: "home.removed",
    values: { count },
    ...(forgotten !== null && { action: { label: "home.undo", run: restore } }),
  });
}
