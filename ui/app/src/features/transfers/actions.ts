import type { TaskId } from "@goodfiles/contracts";
import { call } from "../../core/bridge";
import { navigate } from "../../core/navigation";
import { showError } from "../../core/notice";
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
export const retryTask = (task: TaskId) => call("ops.retryFailed", { task }).catch(showError);
export const elevateTask = (task: TaskId) => call("ops.retryElevated", { task }).catch(showError);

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
