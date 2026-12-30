// Puts an earlier version in the place of a file. It goes on when the dialog is closed, and what
// came of it is told wherever the reader is by then.
import type { Operation, TaskId, Version } from "@goodfiles/contracts";
import { create } from "zustand";
import { HostError } from "../../core/bridge";
import { useEnvironment } from "../../core/environment";
import { showError } from "../../core/notice";
import { useSettings } from "../../core/settings";
import { ask } from "../operations/ask";
import { moment } from "../operations/attention";
import { ConfirmDialog } from "../operations/confirm-dialog";
import { attempt, elevate, type Outcome, tell } from "../operations/perform";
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
  if (subject.path === "" || getState().tasks.has(subject.path)) return;
  const yes = await ask(
    (asking) => (
      <ConfirmDialog
        asking={asking}
        title={t("properties.restoreTitle")}
        description={t("properties.restoreDescription", { name: shortName(subject.name), time })}
        confirm={t("properties.restoreConfirm")}
      />
    ),
    moment(),
  );
  if (!yes || getState().tasks.has(subject.path)) return;
  const operation: Operation = { kind: "restoreVersion", version: path, target: subject.path };
  await carryOut(subject, path, operation, () =>
    attempt(operation, { onStart: (task) => track(subject.path, task) }),
  );
}

/** `run` resolves to `null` when the reader has given it up. */
async function carryOut(
  subject: Subject,
  version: string,
  operation: Operation,
  run: () => Promise<Outcome | null>,
): Promise<void> {
  const isShown = () => {
    const { open, subject: shown } = useProperties.getState();
    return open && shown === subject;
  };
  const mayElevate = useSettings.getState()["settings.protectedFolders"] !== "never";
  track(subject.path, null);
  setState({ done: null });
  if (isShown()) useProperties.setState({ error: null, elevate: null });
  try {
    const outcome = await run();
    if (!outcome || (isShown() && outcome.status.state === "cancelled")) return;
    const { status } = outcome;
    const [failure] = status.failures;
    if (!isShown()) tell(operation, outcome);
    else if (failure) {
      const again = async () => {
        track(subject.path, status.task);
        const next = await elevate(status, null);
        return next && { ...outcome, status: next };
      };
      const isDenied = mayElevate && failure.error.code === "accessDenied";
      useProperties.setState({
        error: new HostError(failure.error),
        elevate: isDenied ? () => carryOut(subject, version, operation, again) : null,
      });
    } else if (status.state === "done") {
      clearChecksums();
      setState({ done: { subject, version } });
      await readAgain();
    }
  } catch (error) {
    if (isShown() && error instanceof HostError) {
      useProperties.setState({ error, elevate: null });
    } else showError(error);
  } finally {
    track(subject.path, undefined);
  }
}
