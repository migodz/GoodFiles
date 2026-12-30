import type { TaskId } from "@goodfiles/contracts";
import { call, HostError } from "../../core/bridge";
import { navigate } from "../../core/navigation";
import { showError, showNotice } from "../../core/notice";
import { selectWhenListed } from "../operations/perform";
import { unlessEnded, useTasks } from "../operations/tasks";
import { transfersOf } from "./model";

export const pauseTask = (task: TaskId) => call("ops.pause", { task }).catch(unlessEnded(task));
export const resumeTask = (task: TaskId) => call("ops.resume", { task }).catch(unlessEnded(task));

const succeeds = (answer: Promise<unknown>): Promise<boolean> =>
  answer.then(
    () => true,
    (error: unknown) => {
      showError(error);
      return false;
    },
  );

/** `null` stands for all items that failed. */
export const retry = (task: TaskId, failures: number[] | null) =>
  succeeds(call("ops.retryFailed", { task, failures }));
export const skip = (task: TaskId, failures: number[]) =>
  succeeds(call("ops.skipFailed", { task, failures }));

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
    const operation = useTasks.getState().tasks.get(task)?.status.operation;
    if (!path || !operation) return;
    // An archive is named by its own path, not by the folder that it lies in.
    const name = operation.kind === "compress" ? operation.target?.split("\\").at(-1) : null;
    const target = name ? `${path.replace(/\\$/, "")}\\${name}` : path;
    await call("ops.changeTarget", { task, target });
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

/** `items` are selected there. */
export function openTarget(path: string | null, items: readonly string[] = []): void {
  if (!path) return;
  navigate.to({ kind: "folder", path });
  selectWhenListed(items);
}
