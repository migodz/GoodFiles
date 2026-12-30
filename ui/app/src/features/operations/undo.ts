import { call, HostError } from "../../core/bridge";
import { showError, showNotice } from "../../core/notice";
import { adopt, whenEnded } from "./tasks";

/** Undoes or repeats the latest change, and says so when that is not possible. */
export async function reverse(method: "ops.undo" | "ops.redo"): Promise<void> {
  let task: number;
  try {
    ({ task } = await call(method));
    adopt(task);
  } catch (error) {
    if (!(error instanceof HostError) || error.info.code !== "notFound") throw error;
    const text = method === "ops.undo" ? "operations.nothingToUndo" : "operations.nothingToRedo";
    showNotice({ kind: "info", text });
    return;
  }
  const { state, failures } = await whenEnded(task);
  const reason = failures[0]?.error;
  if (reason && (state === "failed" || state === "partial")) showError(new HostError(reason));
}
