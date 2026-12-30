import type { TaskId } from "@goodfiles/contracts";
import { call, HostError } from "../../core/bridge";
import { navigate } from "../../core/navigation";
import { showError, showNotice } from "../../core/notice";
import { isEnded } from "../operations/progress";
import { useTasks } from "../operations/tasks";
import { transfersOf } from "./model";

/** An operation can end while its button is pressed; that is no failure. */
const unlessEnded = (task: TaskId) => (error: unknown) => {
  const status = useTasks.getState().tasks.get(task)?.status;
  if (status && !isEnded(status.state)) showError(error);
};

export const pauseTask = (task: TaskId) => call("ops.pause", { task }).catch(unlessEnded(task));
export const resumeTask = (task: TaskId) => call("ops.resume", { task }).catch(unlessEnded(task));
export const cancelTask = (task: TaskId) => call("ops.cancel", { task }).catch(unlessEnded(task));

/** `null` stands for all items that failed. */
export const retry = (task: TaskId, failures: number[] | null) =>
  call("ops.retryFailed", { task, failures }).catch(showError);
export const skip = (task: TaskId, failures: number[]) =>
  call("ops.skipFailed", { task, failures }).catch(showError);

export async function elevate(task: TaskId, failures: number[] | null): Promise<void> {
  try {
    await call("ops.retryElevated", { task, failures });
  } catch (error) {
    const declined = error instanceof HostError && error.info.code === "cancelled";
    if (declined) showNotice({ kind: "error", text: "transfers.elevationCancelled" });
    else showError(error);
  }
}

/** Only for an operation that has not written anything yet. */
export async function changeTarget(task: TaskId): Promise<void> {
  try {
    const { path } = await call("shell.pick", {
      kind: "folder",
      suggestedName: null,
      extensions: [],
    });
    if (path) await call("ops.changeTarget", { task, target: path });
  } catch (error) {
    showError(error);
  }
}

const active = () => transfersOf(useTasks.getState().tasks).active;

export function pauseAll(): void {
  for (const { status } of active()) if (status.state !== "paused") void pauseTask(status.task);
}

export function resumeAll(): void {
  for (const { status } of active()) if (status.state === "paused") void resumeTask(status.task);
}

export function openTarget(path: string | null): void {
  if (path) navigate.to({ kind: "folder", path });
}
