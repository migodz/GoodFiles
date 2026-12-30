import type { JournalEntry, OperationStatus, TaskParams } from "@goodfiles/contracts";
import { call, HostError } from "../../core/bridge";
import { type Notice, showError, showNotice } from "../../core/notice";
import type { Outcome } from "./perform";
import { reversedText } from "./results";
import { adopt, whenEnded } from "./tasks";

/** Undoes or repeats the latest change, and says so when that is not possible. */
export async function reverse(method: "ops.undo" | "ops.redo"): Promise<void> {
  const nothing = method === "ops.undo" ? "operations.nothingToUndo" : "operations.nothingToRedo";
  await carryOut(() => call(method), nothing);
}

/** Entries that may have been added since, which are more than anyone makes during a notice. */
const RECENT = 50;
/** Between the clock of the host and that of the interface. */
const TOLERANCE_MS = 1500;

/** For the notice about an operation that the host can take back, whatever was done after it. */
export const undoable = (
  outcome: Pick<Outcome, "status" | "startedMs" | "endedMs">,
): Pick<Notice, "action"> =>
  outcome.status.canUndo
    ? {
        action: {
          label: "operations.command.undo",
          run: () =>
            carryOut(async () => {
              const journal = await call("ops.journal", {
                limit: RECENT,
                part: "all",
                before: null,
              });
              const entry = entryOf(journal.entries, outcome);
              if (!entry) throw new HostError({ code: "notFound" });
              return call("ops.undoEntry", { entry: entry.id });
            }, "operations.nothingToUndo"),
        },
      }
    : {};

/**
 * The record of an operation, by everything that is known about it: another window can have done
 * something similar. `null` when more than one could be meant, so that nothing else is undone.
 */
export function entryOf(
  entries: readonly JournalEntry[],
  { status, startedMs, endedMs }: Pick<Outcome, "status" | "startedMs" | "endedMs">,
): JournalEntry | null {
  const own = status.operation;
  const [entry, ...more] = entries.filter(
    ({ operation, atMs }) =>
      atMs >= startedMs - TOLERANCE_MS &&
      atMs <= endedMs + TOLERANCE_MS &&
      operation.kind === own.kind &&
      operation.origin.kind === own.origin.kind &&
      operation.source === own.source &&
      operation.target === own.target &&
      operation.sample === own.sample &&
      operation.chosenItems === own.chosenItems,
  );
  return entry && more.length === 0 && entry.canUndo && !entry.undone ? entry : null;
}

async function carryOut(start: () => Promise<TaskParams>, nothing: string): Promise<void> {
  let task: number;
  try {
    ({ task } = await start());
    adopt(task);
  } catch (error) {
    if (!(error instanceof HostError) || error.info.code !== "notFound") throw error;
    showNotice({ kind: "info", text: nothing });
    return;
  }
  tellReversed(await whenEnded(task));
}

function tellReversed(status: OperationStatus): void {
  const { state, step, failures, failedItems, doneItems } = status;
  const reason = failures[0]?.error;
  if (state === "done") showNotice({ kind: "success", ...reversedText(status) });
  else if (!reason || state === "cancelled") return;
  else if (step === "undo" && state === "partial") {
    const values = { done: doneItems, failed: failedItems };
    showNotice({ kind: "error", text: "operations.undoPartial", values });
  } else if (step === "undo" && reason.code === "changed") {
    showNotice({ kind: "error", text: "operations.undoFailed" });
  } else showError(new HostError(reason));
}
