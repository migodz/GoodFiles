import type { OperationStatus, TaskParams } from "@goodfiles/contracts";
import { call, HostError } from "../../core/bridge";
import { type Notice, notify, showError } from "../../core/notice";
import { moment } from "./attention";
import { noticeId } from "./notice-id";
import { reversedText } from "./results";
import { adopt } from "./start";
import { whenEnded } from "./tasks";

/** Undoes or repeats the latest change, and says so when that is not possible. */
export async function reverse(method: "ops.undo" | "ops.redo"): Promise<void> {
  const nothing = method === "ops.undo" ? "operations.nothingToUndo" : "operations.nothingToRedo";
  await carryOut(() => call(method), nothing);
}

/** For the notice about an operation that the host can take back, whatever was done after it. */
export const undoable = ({
  status: { canUndo, entry },
}: {
  status: OperationStatus;
}): Pick<Notice, "action"> =>
  canUndo && entry !== null
    ? {
        action: {
          text: "operations.command.undo",
          shortcut: "Ctrl+Z",
          run: () => carryOut(() => call("ops.undoEntry", { entry }), "operations.nothingToUndo"),
        },
      }
    : {};

async function carryOut(start: () => Promise<TaskParams>, nothing: string): Promise<void> {
  const since = moment();
  let task: number;
  try {
    ({ task } = await start());
    adopt(task, since);
  } catch (error) {
    if (!(error instanceof HostError) || error.info.code !== "notFound") throw error;
    notify({ kind: "info", text: nothing });
    return;
  }
  tellReversed(await whenEnded(task));
}

function tellReversed(status: OperationStatus): void {
  const id = noticeId(status.task);
  const { state, step, failures, failedItems, doneItems } = status;
  const reason = failures[0]?.error;
  if (state === "done") notify({ id, kind: "success", ...reversedText(status) });
  else if (!reason || state === "cancelled") return;
  else if (step === "undo" && state === "partial") {
    const values = { done: doneItems, failed: failedItems };
    notify({ id, kind: "error", text: "operations.undoPartial", values });
  } else if (step === "undo" && reason.code === "changed") {
    notify({ id, kind: "error", text: "operations.undoFailed" });
  } else showError(new HostError(reason));
}
