// Starts an operation, waits for its end, and tells what came of it.
import type { ItemFailure, Operation, OperationStatus, TaskId } from "@goodfiles/contracts";
import { call, HostError, on } from "../../core/bridge";
import { showNotice } from "../../core/notice";
import { useSettings } from "../../core/settings";
import { Selection } from "../folder/selection";
import { useFolder } from "../folder/store";
import { ask } from "./ask";
import { ElevateDialog } from "./confirm-dialog";
import { parentPath } from "./paths";
import { doneText, type Ended, tellFailure } from "./results";
import { openedFolder } from "./selected";
import { startOperation, whenEnded } from "./tasks";
import { undoable } from "./undo";

export type Outcome = Ended;

/** Says what came of it, and offers to undo it. */
export async function perform(operation: Operation): Promise<Outcome> {
  const outcome = await attempt(operation);
  tell(operation, outcome);
  return outcome;
}

export function tell(operation: Operation, outcome: Outcome): void {
  const { status } = outcome;
  if (status.failures.length > 0) {
    tellFailure(status);
    return;
  }
  const text = status.state === "done" ? doneText(operation, outcome) : null;
  if (text) showNotice({ kind: "success", ...text, ...undoable(status) });
}

/** Leaves it to the caller to deal with what failed. Asks for administrator rights if needed. */
export async function attempt(
  operation: Operation,
  onStart?: (task: TaskId) => void,
): Promise<Outcome> {
  // They can arrive before the number of the task is known.
  const arrived = new Map<number, string[]>();
  const stop = on("ops.itemsChanged", ({ task, created, moved }) => {
    const paths = [...created, ...moved.map(({ to }) => to)];
    arrived.set(task, [...(arrived.get(task) ?? []), ...paths]);
  });
  try {
    const task = await startOperation(operation);
    onStart?.(task);
    const status = await withRights(operation, await whenEnded(task));
    return { status, created: arrived.get(task) ?? [] };
  } finally {
    stop();
  }
}

/** Nothing at all could be done, for lack of rights alone. */
const isDenied = ({ state, hasChanges, failures, failedItems }: OperationStatus): boolean =>
  (state === "failed" || state === "partial") &&
  !hasChanges &&
  failedItems > 0 &&
  failures.length === failedItems &&
  failures.every(({ error }) => error.code === "accessDenied");

/** The item when it is a single one, or else the folder that the change was meant for. */
function nameOfDenied(operation: Operation, { failures }: OperationStatus): string {
  const path = failures[0]?.error.path ?? "";
  const target = "target" in operation ? operation.target : null;
  const named = target ?? (failures.length === 1 ? path : parentPath(path));
  return named.split("\\").findLast(Boolean) ?? named;
}

async function withRights(operation: Operation, status: OperationStatus): Promise<OperationStatus> {
  if (!isDenied(status) || useSettings.getState()["settings.protectedFolders"] === "never") {
    return status;
  }
  const { task } = status;
  const name = nameOfDenied(operation, status);
  if (await ask((asking) => <ElevateDialog asking={asking} name={name} />)) {
    try {
      const ended = whenEnded(task, status);
      await call("ops.retryElevated", { task, failures: null });
      return await ended;
    } catch (error) {
      if (!(error instanceof HostError) || error.info.code !== "cancelled") throw error;
      showNotice({ kind: "error", text: "operations.notElevated" });
    }
  }
  await forgetFailures(status);
  return { ...status, state: "cancelled" };
}

/** Given up, or tried again in another way: they do not stay in the list of transfers. */
export async function forgetFailures(
  { task, failures: all }: OperationStatus,
  those: readonly ItemFailure[] = all,
): Promise<void> {
  const failures = those.map(({ id }) => id);
  await call("ops.skipFailed", { task, failures }).catch(() => undefined);
}

/** New items appear in the list a moment later than they are made. */
const PATIENCE_MS = 5000;

/** Selects them as soon as the list has them, unless the reader has gone on to something else. */
export const selectCreated = ({ created }: Pick<Outcome, "created">): void => {
  const folder = openedFolder();
  if (folder) selectIn(folder.path, created);
};

/** The same in the folder that is about to open. */
export function selectWhenListed(paths: readonly string[]): void {
  const [first] = paths;
  if (!first) return;
  const wanted = norm(parentPath(first));
  const isOpen = () => {
    const folder = openedFolder();
    return folder !== null && norm(folder.path) === wanted;
  };
  if (isOpen()) {
    selectIn(wanted, paths);
    return;
  }
  const stop = useFolder.subscribe(() => {
    if (!isOpen()) return;
    // First, because selecting changes the store again.
    stop();
    clearTimeout(timer);
    selectIn(wanted, paths);
  });
  const timer = setTimeout(stop, PATIENCE_MS);
}

const norm = (path: string) => path.replace(/\\+$/, "").toLowerCase();

function selectIn(folder: string, created: readonly string[]): void {
  const here = norm(folder);
  const names = new Set(
    created
      .filter((path) => norm(parentPath(path)) === here)
      .map((path) => path.slice(path.lastIndexOf("\\") + 1)),
  );
  if (names.size === 0) return;
  const { opened, selection } = useFolder.getState();
  const look = (): boolean => {
    const { listing, ...now } = useFolder.getState();
    if (!listing || now.opened !== opened) return true;
    if (now.selection.in(listing.ids()).some((id) => !selection.has(id))) return true;
    const ids = listing.find(names);
    if (ids.length < names.size) return false;
    const current = listing.rowOf(ids[0] ?? 0);
    useFolder.setState({ selection: Selection.of(ids), current, reveal: { row: current } });
    return true;
  };
  if (look()) return;
  const stop = useFolder.subscribe(() => {
    if (look()) end();
  });
  const timer = setTimeout(() => end(), PATIENCE_MS);
  const end = () => {
    stop();
    clearTimeout(timer);
  };
}
