// Asks before a transfer is given up. It goes on until the question is answered.
import type { OperationStatus, TaskId } from "@goodfiles/contracts";
import { useEffect } from "react";
import { useText } from "../../core/environment";
import { type Asking, ask } from "../operations/ask";
import { moment } from "../operations/attention";
import { ConfirmDialog } from "../operations/confirm-dialog";
import { isEnded } from "../operations/progress";
import { cancelTask, useTasks } from "../operations/tasks";
import { transfersOf, verbOf } from "./model";
import { useWords } from "./words";

export async function askToCancel(task: TaskId): Promise<void> {
  if (await ask((asking) => <CancelDialog asking={asking} task={task} />, moment()))
    await cancelTask(task);
}

export async function askToCancelAll(): Promise<void> {
  // Only what is counted in the question, and not what is started while it is open.
  const tasks = activeOf(useTasks.getState().tasks);
  if (tasks.length === 0) return;
  if (!(await ask((asking) => <CancelAllDialog asking={asking} tasks={tasks} />, moment()))) return;
  const left = new Set(activeOf(useTasks.getState().tasks));
  await Promise.all(tasks.filter((task) => left.has(task)).map(cancelTask));
}

const activeOf = (tasks: Parameters<typeof transfersOf>[0]): TaskId[] =>
  transfersOf(tasks).active.map(({ status }) => status.task);

/** There is nothing to ask any more once everything has ended. */
function useCloseWhen(ended: boolean, { open, answer }: Asking): void {
  useEffect(() => {
    if (open && ended) answer(false);
  }, [open, ended, answer]);
}

/** What has been done already, and stays so. */
const DONE = {
  copy: ["transfers.cancelDone", "transfers.cancelNone"],
  move: ["transfers.cancelMoved", "transfers.cancelNotMoved"],
  other: ["transfers.cancelOther", "transfers.cancelNotBegun"],
} as const;

function doneOf({ operation, step, doneItems }: OperationStatus): [text: string, count: number] {
  const verb = verbOf(operation.kind, step);
  const [some, none] = DONE[verb === "copy" || verb === "move" ? verb : "other"];
  return [doneItems > 0 ? some : none, doneItems];
}

function CancelDialog({ asking, task }: { asking: Asking; task: TaskId }) {
  const { t } = useText();
  const status = useTasks(({ tasks }) => tasks.get(task)?.status);
  useCloseWhen(!status || isEnded(status.state), asking);
  const words = useWords();
  const [text, count] = status ? doneOf(status) : ["", 0];
  const name = status ? words.name(status.operation, status.totalItems) : "";
  return (
    <ConfirmDialog
      asking={asking}
      title={t("transfers.cancelTitle")}
      description={text && t("transfers.cancelDescription", { name, done: t(text, { count }) })}
      confirm={t("transfers.cancelConfirm")}
      keep={t("transfers.cancelKeep")}
      careful
    />
  );
}

function CancelAllDialog({ asking, tasks }: { asking: Asking; tasks: readonly TaskId[] }) {
  const { t } = useText();
  const count = useTasks(({ tasks: all }) => {
    const left = new Set(activeOf(all));
    return tasks.filter((task) => left.has(task)).length;
  });
  useCloseWhen(count === 0, asking);
  return (
    <ConfirmDialog
      asking={asking}
      title={t("transfers.cancelAllTitle")}
      description={t("transfers.cancelAllDescription", { count })}
      confirm={t("transfers.cancelAllConfirm")}
      keep={t("transfers.cancelKeep")}
      careful
    />
  );
}
