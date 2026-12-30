import type { OperationStatus, OperationSummary, TaskParams } from "@goodfiles/contracts";
import { call, HostError } from "../../core/bridge";
import { type Notice, showError, showNotice } from "../../core/notice";
import { reversedText } from "./results";
import { adopt, whenEnded } from "./tasks";

/** Undoes or repeats the latest change, and says so when that is not possible. */
export async function reverse(method: "ops.undo" | "ops.redo"): Promise<void> {
  const nothing = method === "ops.undo" ? "operations.nothingToUndo" : "operations.nothingToRedo";
  await carryOut(() => call(method), nothing);
}

/** Entries that may have been added since, which are more than anyone makes during a notice. */
const RECENT = 50;

/** For the notice about an operation that the host can take back. */
export const undoable = ({ canUndo, operation }: OperationStatus): Pick<Notice, "action"> =>
  canUndo ? undoOf(operation) : {};

/** Undoes this one, whatever was done after it. */
export const undoOf = ({ kind, target, sample }: OperationSummary): Pick<Notice, "action"> => ({
  action: {
    label: "operations.command.undo",
    run: () =>
      carryOut(async () => {
        const { entries } = await call("ops.journal", { limit: RECENT, part: "all", before: null });
        const entry = entries.find(
          ({ operation, canUndo }) =>
            canUndo &&
            operation.kind === kind &&
            operation.target === target &&
            operation.sample === sample,
        );
        if (!entry) throw new HostError({ code: "notFound" });
        return call("ops.undoEntry", { entry: entry.id });
      }, "operations.nothingToUndo"),
  },
});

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
