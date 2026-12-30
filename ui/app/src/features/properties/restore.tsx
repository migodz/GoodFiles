// Puts an earlier version in the place of a file. It goes on when the dialog is closed, and what
// came of it is told wherever the reader is by then.
import type { Operation, TaskId, Version } from "@goodfiles/contracts";
import { create } from "zustand";
import { HostError } from "../../core/bridge";
import { useEnvironment } from "../../core/environment";
import { showError } from "../../core/notice";
import { ask } from "../operations/ask";
import { ConfirmDialog } from "../operations/confirm-dialog";
import { attempt, tell } from "../operations/perform";
import { shortName } from "../operations/short-name";
import { clearChecksums } from "./checksums";
import { readAgain, type Subject, useProperties } from "./store";

interface Restoring {
  /** By the path of the file. `null` until the number of the task is known. */
  tasks: ReadonlyMap<string, TaskId | null>;
  /** The version that was restored last, while the dialog of its file is open. */
  done: { subject: Subject; version: string } | null;
}

export const useRestoring = create<Restoring>(() => ({ tasks: new Map(), done: null }));
const { getState, setState } = useRestoring;

const track = (path: string, task: TaskId | null | undefined) =>
  setState(({ tasks }) => {
    const next = new Map(tasks);
    if (task === undefined) next.delete(path);
    else next.set(path, task);
    return { tasks: next };
  });

/** `time` says which version it is. */
export async function restore(subject: Subject, { path }: Version, time: string): Promise<void> {
  const { t } = useEnvironment.getState().translator;
  if (getState().tasks.has(subject.path)) return;
  const yes = await ask((asking) => (
    <ConfirmDialog
      asking={asking}
      title={t("properties.restoreTitle")}
      description={t("properties.restoreDescription", { name: shortName(subject.name), time })}
      confirm={t("properties.restoreConfirm")}
    />
  ));
  if (!yes || getState().tasks.has(subject.path)) return;
  const operation: Operation = { kind: "restoreVersion", version: path, target: subject.path };
  const isShown = () => {
    const { open, subject: shown } = useProperties.getState();
    return open && shown === subject;
  };
  track(subject.path, null);
  setState({ done: null });
  try {
    const outcome = await attempt(operation, (task) => track(subject.path, task));
    const [failure] = outcome.status.failures;
    if (!isShown()) tell(operation, outcome);
    else if (failure) useProperties.setState({ error: new HostError(failure.error) });
    else if (outcome.status.state === "done") {
      clearChecksums();
      setState({ done: { subject, version: path } });
      await readAgain();
    }
  } catch (error) {
    if (isShown() && error instanceof HostError) useProperties.setState({ error });
    else showError(error);
  } finally {
    track(subject.path, undefined);
  }
}
