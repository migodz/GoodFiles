// Brings back what is in the recycle bin.
import type { Operation, OperationStatus, RecycledItem } from "@goodfiles/contracts";
import { call } from "../../core/bridge";
import { useLocations } from "../../core/locations";
import { navigate } from "../../core/navigation";
import { notify, showError } from "../../core/notice";
import { noticeId } from "../operations/notice-id";
import { parentPath, pathSteps } from "../operations/paths";
import {
  attempt,
  forgetFailures,
  type Outcome,
  selectWhenListed,
  tell,
} from "../operations/perform";
import { shortName } from "../operations/short-name";
import { showProperties } from "../properties/store";
import { type OfDrive, type Selected, useBin } from "./state";
import { hideDrive, hideItems, scopeOf } from "./store";

const { getState } = useBin;

/** To where they were, or into `target`. */
export async function restore(
  ids: readonly string[],
  target: string | null = null,
): Promise<OperationStatus | null> {
  if (ids.length === 0) return null;
  const only = ids.length === 1 && getState().items.find(({ id }) => id === ids[0]);
  const show = hideItems(ids);
  try {
    return await carryOut({ kind: "restore", items: [...ids], target }, only || null);
  } catch (error) {
    showError(error);
    return null;
  } finally {
    await show();
  }
}

export async function restoreSelected({ items }: Selected): Promise<void> {
  await restore(items.map(({ id }) => id));
}

export async function restoreTo({ items }: Selected): Promise<void> {
  await restoreInto(items.map(({ id }) => id));
}

/** Everything on the chosen drives, also what has not been read yet. */
export async function restoreAll({ drive }: OfDrive): Promise<void> {
  if (getState().restoring) return;
  const show = hideDrive(drive);
  try {
    await carryOut({ kind: "restoreAll", scope: scopeOf(drive) });
  } catch (error) {
    showError(error);
  } finally {
    await show();
  }
}

/** Says what came of it. */
async function carryOut(
  operation: Operation,
  only: RecycledItem | null = null,
): Promise<OperationStatus> {
  const outcome = await attempt(operation);
  const { status } = outcome;
  const [first] = status.failures;
  if (status.state === "cancelled") notify({ kind: "info", text: "recycle-bin.cancelled" });
  else if (only && first && status.failedItems === 1) {
    // Its folder was to be made again, on a drive that is gone or in a place that is protected.
    const noFolder = first.error.code === "notFound" || !only.originalFolderExists;
    notify({
      kind: "error",
      text: noFolder ? "recycle-bin.restoreFailed" : "recycle-bin.notRestored",
      values: { name: only.name },
      ...(!noFolder && { detail: `error.${first.error.code}` }),
      action: { text: "recycle-bin.chooseFolder", run: () => restoreInto([only.id], status) },
    });
  } else if (!tellWhere(outcome)) tell(operation, outcome);
  return status;
}

/** With the way there, when everything is back in one folder. */
function tellWhere({ status, created }: Outcome): boolean {
  const [first] = created;
  const isWhole = status.state === "done" && status.skippedItems === 0;
  if (!isWhole || first === undefined) return false;
  const folder = parentPath(first);
  const isHere = (path: string) => parentPath(path).toLowerCase() === folder.toLowerCase();
  if (!created.every(isHere)) return false;
  const run = () => {
    navigate.to({ kind: "folder", path: folder });
    selectWhenListed(created);
  };
  const name = shortName(first.slice(first.lastIndexOf("\\") + 1));
  const steps = pathSteps(folder, useLocations.getState().items);
  notify({
    id: noticeId(status.task),
    kind: "success",
    ...(created.length === 1
      ? {
          text: "recycle-bin.restoredOne",
          values: { name, folder: shortName(steps.at(-1) ?? folder) },
        }
      : { text: "operations.done.restored", values: { count: created.length } }),
    action: { text: "recycle-bin.showInFolder", run },
    adds: { to: `restored ${folder.toLowerCase()}`, many: "operations.done.restored" },
  });
  return true;
}

/** `failed` is the attempt that this one takes the place of. */
async function restoreInto(
  ids: readonly string[],
  failed: OperationStatus | null = null,
): Promise<void> {
  try {
    const { path } = await call("shell.pick", {
      kind: "folder",
      suggestedName: null,
      extensions: [],
    });
    if (!path) return;
    const status = await restore(ids, path);
    if (failed && status?.state === "done") await forgetFailures(failed);
  } catch (error) {
    showError(error);
  }
}

/** The dialog shows where they were. They can only be changed once they are restored. */
export function openSelected({ items }: Pick<Selected, "items">): void {
  const [first] = items;
  if (!first) return;
  showProperties({
    items: items.map(({ id }) => ({ kind: "path", path: id })),
    count: items.length,
    name: first.name,
    path: first.originalPath,
    kind: first.kind,
    modifiedMs: 0,
    folder: parentPath(first.originalPath),
    hasFolder: items.some(({ kind }) => kind === "folder"),
    canWrite: false,
    inBin: true,
  });
}
