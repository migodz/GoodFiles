// Starts an operation, waits for its end, and tells what came of it.
import type { Operation, OperationStatus } from "@goodfiles/contracts";
import { HostError, on } from "../../core/bridge";
import { showError } from "../../core/notice";
import { Selection } from "../folder/selection";
import { useFolder } from "../folder/store";
import { parentPath } from "./paths";
import { openedFolder } from "./selected";
import { startOperation, whenEnded } from "./tasks";

export interface Outcome {
  status: OperationStatus;
  /** Paths that did not exist before. */
  created: readonly string[];
}

/** A failure is shown to the user. */
export async function perform(operation: Operation): Promise<Outcome> {
  const outcome = await attempt(operation);
  const { state, failures } = outcome.status;
  const [first] = failures;
  if (first && state !== "cancelled") showError(new HostError(first.error));
  return outcome;
}

/** Leaves it to the caller to deal with what failed. */
export async function attempt(operation: Operation): Promise<Outcome> {
  // They can arrive before the number of the task is known.
  const arrived = new Map<number, string[]>();
  const stop = on("ops.itemsChanged", ({ task, created, moved }) => {
    const paths = [...created, ...moved.map(({ to }) => to)];
    arrived.set(task, [...(arrived.get(task) ?? []), ...paths]);
  });
  try {
    const task = await startOperation(operation);
    const status = await whenEnded(task);
    return { status, created: arrived.get(task) ?? [] };
  } finally {
    stop();
  }
}

/** New items appear in the list a moment later than they are made. */
const PATIENCE_MS = 5000;

/** Selects them as soon as the list has them, unless the reader has gone on to something else. */
export function selectCreated({ created }: Outcome): void {
  const folder = openedFolder();
  if (!folder) return;
  const here = folder.path.replace(/\\+$/, "").toLowerCase();
  const names = new Set(
    created
      .filter((path) => parentPath(path).replace(/\\+$/, "").toLowerCase() === here)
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
