// Starts an operation, waits for its end, and tells what came of it.
import type { ItemFailure, Operation, OperationStatus, TaskId } from "@goodfiles/contracts";
import { call, HostError, on } from "../../core/bridge";
import { notify, useNotices } from "../../core/notice";
import { now } from "../../core/params";
import { useSettings } from "../../core/settings";
import { Selection } from "../folder/selection";
import { useFolder } from "../folder/store";
import { ask } from "./ask";
import { hasGoneOn, type Moment, moment } from "./attention";
import { ElevateDialog } from "./confirm-dialog";
import { noticeId } from "./notice-id";
import { parentPath } from "./paths";
import { doneText, type Ended, failureNotice } from "./results";
import { openedFolder } from "./selected";
import { startOperation } from "./start";
import { whenEnded } from "./tasks";
import { undoable } from "./undo";

export interface Outcome extends Ended {
  /** What was selected when it began, and in which list. */
  selection: Selection;
  listing: number | undefined;
  /** When it was started, as far as the reader is concerned. */
  since: Moment;
}

/** Says what came of it, and offers to undo it. */
export async function perform(operation: Operation, since = moment()): Promise<Outcome> {
  const outcome = await attempt(operation, { since });
  tell(operation, outcome);
  return outcome;
}

/** `failures` are those that the caller has not dealt with. */
export function tell(
  operation: Operation,
  outcome: Outcome,
  failures: readonly ItemFailure[] = outcome.status.failures,
): void {
  const { status } = outcome;
  // Of its own failures, the status has only the first ones.
  const isAll = failures === status.failures;
  const failed = isAll ? status.failedItems : failures.length;
  if (failures.length > 0) {
    const mayElevate = useSettings.getState()["settings.protectedFolders"] !== "never";
    const notice = failureNotice(status, failures, failed, mayElevate);
    const denied = failures.filter(({ error }) => error.code === "accessDenied");
    const action = {
      text: "operations.retryElevated",
      run: () =>
        retryElevated(
          operation,
          outcome,
          isAll ? idsOf(status, denied) : denied.map(({ id }) => id),
        ),
    };
    const id = noticeId(status.task);
    if (!notice) return;
    notify({ id, ...notice, ...(mayElevate && denied.length > 0 && { action }) });
    if (failed === 1) void tellBlocker(id, failures[0]);
    return;
  }
  const text = status.state === "done" ? doneText(operation, outcome) : null;
  if (text) notify({ id: noticeId(status.task), kind: "success", ...text, ...undoable(outcome) });
}

/** Which app uses the file, as soon as that is known and while the notice is still there. */
async function tellBlocker(id: string, failure: ItemFailure | undefined): Promise<void> {
  const { code, path } = failure?.error ?? {};
  if (code !== "inUse" || !path) return;
  // The reason without a name is enough.
  const { apps } = await call("ops.blockers", { paths: [path] }).catch(() => ({ apps: [] }));
  const [first] = apps;
  const shown = useNotices.getState().notices.find((notice) => notice.id === id);
  if (!first || shown?.kind !== "error" || shown.leaving) return;
  const { version: _, since: __, ...notice } = shown;
  notify({ ...notice, detail: "transfers.usedBy", detailValues: { app: first.name } });
}

/** `null` for all: only the first 100 are known here, so all are meant when there are more. */
export const idsOf = ({ failures, failedItems }: OperationStatus, some: readonly ItemFailure[]) =>
  failedItems > failures.length || some.length === failures.length
    ? null
    : some.map(({ id }) => id);

async function retryElevated(
  operation: Operation,
  outcome: Outcome,
  failures: number[] | null,
): Promise<void> {
  const { status } = outcome;
  const next = await elevate(status, failures);
  if (next) tell(operation, { ...outcome, status: next });
}

/** `null` when the rights were not given. */
export async function elevate(
  status: OperationStatus,
  failures: number[] | null,
): Promise<OperationStatus | null> {
  try {
    const ended = whenEnded(status.task, status);
    await call("ops.retryElevated", { task: status.task, failures });
    return await ended;
  } catch (error) {
    if (!(error instanceof HostError) || error.info.code !== "cancelled") throw error;
    notify({ kind: "error", text: "operations.notElevated" });
    return null;
  }
}

interface AttemptOptions {
  onStart?: (task: TaskId) => void;
  /** Before the question about administrator rights: nothing has changed so far. */
  onDenied?: () => void;
  since?: Moment;
}

/** Leaves it to the caller to deal with what failed. Asks for administrator rights if needed. */
export async function attempt(
  operation: Operation,
  { onStart, onDenied, since = moment() }: AttemptOptions = {},
): Promise<Outcome> {
  // They can arrive before the number of the task is known.
  const arrived = new Map<number, string[]>();
  const startedMs = now().getTime();
  const { selection, listing } = useFolder.getState();
  const stop = on("ops.itemsChanged", ({ task, created, moved, restored }) => {
    const paths = [...created, ...[...moved, ...restored].map(({ to }) => to)];
    arrived.set(task, [...(arrived.get(task) ?? []), ...paths]);
  });
  try {
    const task = await startOperation(operation, since);
    onStart?.(task);
    const ended = await whenEnded(task);
    if (isDenied(ended)) onDenied?.();
    const status = await withRights(operation, ended, startedMs, since);
    const created = arrived.get(task) ?? [];
    return { status, created, selection, listing: listing?.id, since };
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

/** Whoever has waited longer may be busy with something else, so a notice tells it instead. */
const ATTENTION_MS = 2000;

async function withRights(
  operation: Operation,
  status: OperationStatus,
  startedMs: number,
  since: Moment,
): Promise<OperationStatus> {
  const mayAsk = useSettings.getState()["settings.protectedFolders"] !== "never";
  if (!mayAsk || !isDenied(status)) return status;
  if (now().getTime() - startedMs > ATTENTION_MS) return status;
  const name = nameOfDenied(operation, status);
  const yes = await ask((asking) => <ElevateDialog asking={asking} name={name} />, since);
  if (yes === null) return status;
  if (yes) {
    const next = await elevate(status, null);
    if (next) return next;
  }
  await forgetFailures(status);
  return { ...status, state: "cancelled" };
}

/** The host returns at most so many at once. */
const PART = 200;

/** Also those that the status leaves out, because it has only the first 100. */
export async function allFailures({
  task,
  failures,
  failedItems,
}: OperationStatus): Promise<readonly ItemFailure[]> {
  if (failures.length >= failedItems) return failures;
  const all: ItemFailure[] = [];
  while (all.length < failedItems) {
    const { items } = await call("ops.failures", { task, offset: all.length, limit: PART });
    if (items.length === 0) break;
    all.push(...items);
  }
  return all;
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

/** What it began with, as far as it decides whether something else may be selected now. */
type Began = Pick<Outcome, "selection" | "listing" | "since">;

const beginning = (): Began => {
  const { selection, listing } = useFolder.getState();
  return { selection, listing: listing?.id, since: moment() };
};

/** Selects them as soon as the list has them, unless the reader has gone on to something else. */
export const selectCreated = (
  outcome: Pick<Outcome, "created"> & Began,
  onSelected?: (ids: Uint32Array) => void,
): void => {
  const folder = openedFolder();
  if (folder) selectIn(folder.path, outcome.created, outcome, onSelected);
};

/** The same in the folder that is about to open. */
export function selectWhenListed(paths: readonly string[]): void {
  const [first] = paths;
  if (!first) return;
  const wanted = norm(parentPath(first));
  const { since } = beginning();
  const isOpen = () => {
    const folder = openedFolder();
    return folder !== null && norm(folder.path) === wanted;
  };
  const begin = () => selectIn(wanted, paths, { ...beginning(), since });
  if (isOpen()) {
    begin();
    return;
  }
  const stop = useFolder.subscribe(() => {
    if (!isOpen()) return;
    // First, because selecting changes the store again.
    stop();
    clearTimeout(timer);
    begin();
  });
  const timer = setTimeout(stop, PATIENCE_MS);
}

const norm = (path: string) => path.replace(/\\+$/, "").toLowerCase();

/** Apart from items that are gone. */
const isSame = (before: Selection, after: Selection, ids: Uint32Array): boolean =>
  before === after ||
  (after.in(ids).every((id) => before.has(id)) && after.size === before.in(ids).length);

/** Not in another list, and not once something else is selected or the reader has gone on. */
function selectIn(
  folder: string,
  created: readonly string[],
  began: Began,
  onSelected?: (ids: Uint32Array) => void,
): void {
  const here = norm(folder);
  const names = new Set(
    created
      .filter((path) => norm(parentPath(path)) === here)
      .map((path) => path.slice(path.lastIndexOf("\\") + 1)),
  );
  if (names.size === 0) return;
  const look = (): boolean => {
    const { listing, selection } = useFolder.getState();
    if (!listing || listing.id !== began.listing || hasGoneOn(began.since)) return true;
    if (!isSame(began.selection, selection, listing.ids())) return true;
    const ids = listing.find(names);
    if (ids.length < names.size) return false;
    const current = listing.rowOf(ids[0] ?? 0);
    useFolder.setState({ selection: Selection.of(ids), current, reveal: { row: current } });
    onSelected?.(ids);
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
