// Deleting: into the recycle bin where there is one, and otherwise only after a question.
import type { ItemFailure, ItemRef, Operation } from "@goodfiles/contracts";
import { call } from "../../core/bridge";
import { useEnvironment } from "../../core/environment";
import { locationOf, useLocations } from "../../core/locations";
import { showNotice } from "../../core/notice";
import { setSetting, useSettings } from "../../core/settings";
import { ask } from "./ask";
import { DeleteDialog, type Doomed, RecycleDialog } from "./delete-dialog";
import { pathSteps } from "./paths";
import { attempt, forgetFailures, perform, tell } from "./perform";
import {
  countSelected,
  entriesNamed,
  openedFolder,
  type SelectedEntry,
  selectedBytes,
  selectedEntries,
  selectedKinds,
  selectedRefs,
} from "./selected";
import { undoable } from "./undo";

const SHOWN = 3;
/** The host returns at most so many at once. */
const PART = 200;

const doomed = (entry: SelectedEntry, item: ItemRef): Doomed => ({
  item,
  id: entry.path,
  name: entry.name,
  kind: entry.kind,
  modifiedMs: entry.modifiedMs ?? 0,
  size: entry.kind === "folder" ? null : entry.size,
});

/** Why it does not go to the recycle bin, as far as that is not what was asked for. */
function describe({ path, isNetwork }: { path: string; isNetwork: boolean }): string {
  const { t } = useEnvironment.getState().translator;
  const locations = useLocations.getState().items;
  const drive = locationOf(path, locations);
  if (isNetwork || drive?.kind === "network") {
    const location = pathSteps(path, locations).at(-1) ?? path;
    return t("operations.deleteOnNetwork", { location });
  }
  if (drive?.kind === "removable") {
    return t("operations.deleteOnRemovable", { location: drive.label });
  }
  return t("operations.deleteHint");
}

export async function deletePermanently(): Promise<void> {
  const folder = openedFolder();
  // What is selected when the question is asked, not when it is answered.
  const items = selectedRefs();
  if (!folder || items.length === 0) return;
  const shown = selectedEntries(SHOWN).map((entry, i) => doomed(entry, items[i] as ItemRef));
  const count = countSelected();
  const total = selectedKinds().has("folder") ? items : selectedBytes();
  const description = describe(folder);
  const yes = await ask((asking) => (
    <DeleteDialog
      asking={asking}
      items={shown}
      count={count}
      description={description}
      total={total}
    />
  ));
  if (yes) await perform({ kind: "deletePermanently", items });
}

export async function recycle(): Promise<void> {
  const folder = openedFolder();
  if (!folder) return;
  if (!folder.hasRecycleBin) return deletePermanently();
  const items = selectedRefs().filter((item) => !leaving.has(keyOf(item)));
  if (items.length === 0 || !(await mayRecycle(items))) return;
  const keys = items.map(keyOf);
  for (const key of keys) leaving.add(key);
  try {
    await moveToBin(items);
  } finally {
    for (const key of keys) leaving.delete(key);
  }
}

/** On their way to the recycle bin: they can still be in the list when Delete is pressed again. */
const leaving = new Set<string>();
const keyOf = (item: ItemRef) =>
  item.kind === "path" ? item.path : `${item.listing} ${item.entry}`;

async function moveToBin(items: ItemRef[]): Promise<void> {
  const operation: Operation = { kind: "recycle", items };
  const outcome = await attempt(operation);
  const { status } = outcome;
  if (status.state === "cancelled") return;
  const isRefused = ({ error }: ItemFailure) => error.code === "noRecycleBin";
  const refused = status.failures.filter(isRefused);
  if (refused.length === 0) return tell(operation, outcome);
  const others = status.failures.filter((failure) => !isRefused(failure));
  if (others.length > 0) tell(operation, outcome, others);
  const deleted = await deleteRefused(status.task, status.failedItems);
  // They were deleted, or given up.
  await forgetFailures(status, refused);
  if (deleted || others.length > 0 || status.doneItems === 0) return;
  const values = { count: status.doneItems };
  showNotice({ kind: "success", text: "operations.done.recycled", values, ...undoable(outcome) });
}

/** Asks first when the settings say so. */
async function mayRecycle(items: readonly ItemRef[]): Promise<boolean> {
  if (useSettings.getState()["operations.confirmRecycle"] !== true) return true;
  const shown = selectedEntries(SHOWN).map((entry, i) => doomed(entry, items[i] as ItemRef));
  const total = selectedKinds().has("folder") ? items : selectedBytes();
  let again = true;
  const yes = await ask((asking) => (
    <RecycleDialog
      asking={asking}
      items={shown}
      count={items.length}
      total={total}
      onAsk={(value) => {
        again = value;
      }}
    />
  ));
  if (yes && !again) await setSetting("operations.confirmRecycle", false);
  return yes;
}

/** The recycle bin did not take them, so they are only deleted after another question. */
async function deleteRefused(task: number, failed: number): Promise<boolean> {
  const paths: string[] = [];
  for (let offset = 0; offset < failed; offset += PART) {
    const { items } = await call("ops.failures", { task, offset, limit: PART });
    for (const { error } of items) {
      if (error.code === "noRecycleBin" && error.path) paths.push(error.path);
    }
  }
  if (paths.length === 0) return false;
  const known = new Map(entriesNamed(paths).map((entry) => [entry.path, entry]));
  const items = paths.map((path): ItemRef => ({ kind: "path", path }));
  const shown = paths.slice(0, SHOWN).map((path, i): Doomed => {
    const entry = known.get(path);
    const item = items[i] as ItemRef;
    const name = path.slice(path.lastIndexOf("\\") + 1);
    return entry
      ? doomed(entry, item)
      : { item, id: path, name, kind: "other", modifiedMs: 0, size: null };
  });
  const description = useEnvironment.getState().translator.t("operations.deleteTooLarge");
  const yes = await ask((asking) => (
    <DeleteDialog
      asking={asking}
      items={shown}
      count={paths.length}
      description={description}
      total={items}
    />
  ));
  if (yes) await perform({ kind: "deletePermanently", items });
  return yes;
}
