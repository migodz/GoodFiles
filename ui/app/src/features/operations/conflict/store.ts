// Which operation is asked about, and what was answered.
import type { Conflict, OperationStatus, Resolution, TaskId } from "@goodfiles/contracts";
import { create } from "zustand";
import { call } from "../../../core/bridge";
import { activeTab, placeOf } from "../../../core/navigation";
import { showError, showNotice } from "../../../core/notice";
import { askNext, useAsked, waitForDialog } from "../ask";
import { hasGoneOn } from "../attention";
import { shortName } from "../short-name";
import { cancelTask, useTasks } from "../tasks";
import { hasQuestions, isMove } from "./model";

interface Conflicts {
  open: boolean;
  task: TaskId | null;
  /** Nothing has been written yet: closing gives up the whole operation. */
  before: boolean;
  /** Another number each time that it opens. */
  time: number;
  /** `Conflict::id` of this operation. */
  answered: ReadonlySet<number>;
}

export const useConflicts = create<Conflicts>(() => ({
  open: false,
  task: null,
  before: false,
  time: 0,
  answered: new Set(),
}));

const { getState, setState } = useConflicts;

/**
 * Answered as a whole or given up. Not asked about again until the host has taken the answer and
 * then says what is left.
 */
const quiet = new Map<TaskId, OperationStatus | "sending" | undefined>();
const statusOf = (task: TaskId) => useTasks.getState().tasks.get(task)?.status;

function show(task: TaskId, before: boolean): void {
  seen.add(task);
  setState((state) => ({
    open: true,
    task,
    before,
    time: state.time + 1,
    ...(state.task !== task && { answered: new Set() }),
  }));
}

/** For what waits in the list of transfers. */
export const reviewConflicts = (task: TaskId): void => show(task, false);

/**
 * Opens for operations of this window that have not begun to write, while the reader waits for
 * them. A key that was meant for something else would be an answer otherwise.
 */
export function watchConflicts(): void {
  const look = () => {
    const { open, task: shown, answered } = getState();
    const { tasks, own } = useTasks.getState();
    if (open) {
      const status = shown === null ? undefined : statusOf(shown);
      if (!status || !hasQuestions(status, answered)) setState({ open: false });
      return;
    }
    if (useAsked.getState().asking.open) return;
    for (const [task, since] of own) {
      const status = tasks.get(task)?.status;
      if (status?.state !== "needsDecision" || status.hasChanges || told.has(task)) continue;
      if (hasGoneOn(since)) continue;
      const silent = quiet.get(task);
      if (silent === "sending" || silent === status) continue;
      if (!hasQuestions(status, task === shown ? answered : new Set())) continue;
      show(task, true);
      return;
    }
  };
  waitForDialog(() => getState().open);
  useTasks.subscribe(look);
  useTasks.subscribe(tellLate);
  useAsked.subscribe(look);
  useConflicts.subscribe(({ open }, before) => {
    if (!before.open || open) return;
    look();
    askNext();
  });
}

/** Of this window, and told already. */
const told = new Set<TaskId>();
/** The dialog was open for them. */
const seen = new Set<TaskId>();

/** Names that were found taken when something had been written, or the reader had gone on. */
function tellLate(): void {
  const { tasks, own } = useTasks.getState();
  for (const [task, since] of own) {
    const status = tasks.get(task)?.status;
    if (status?.state !== "needsDecision") {
      told.delete(task);
      continue;
    }
    if (told.has(task) || (!status.hasChanges && (seen.has(task) || !hasGoneOn(since)))) continue;
    told.add(task);
    const isReviewed = getState().open && getState().task === task;
    if (isReviewed || placeOf(activeTab()).kind === "transfers") continue;
    const { sample } = status.operation;
    const text = isMove(status) ? "operations.conflict.foundMove" : "operations.conflict.found";
    showNotice({
      kind: "error",
      text,
      values: { name: shortName(sample ?? ""), count: status.openConflicts },
      action: { label: "operations.conflict.review", run: () => reviewConflicts(task) },
    });
  }
}

/** Something was not carried out by choice, which the state of an operation does not tell. */
const leftBehind = new Set<TaskId>();
export const hasLeftBehind = (task: TaskId): boolean => leftBehind.has(task);

/** With `rest`, all others get the same answer. */
export async function decide(
  { id }: Conflict,
  resolution: Resolution,
  rest: boolean,
): Promise<void> {
  const { task, answered, before } = getState();
  if (task === null) return;
  const status = statusOf(task);
  if (resolution === "skip" || resolution === "keepNewer") leftBehind.add(task);
  if (rest) quiet.set(task, "sending");
  const now = new Set(answered).add(id);
  const goesOn = !rest && status !== undefined && hasQuestions(status, now);
  setState({ answered: now, open: goesOn });
  try {
    await call("ops.resolve", {
      task,
      decisions: [{ conflict: id, resolution }],
      rest: rest ? resolution : null,
    });
    if (rest) quiet.set(task, statusOf(task));
  } catch (error) {
    quiet.delete(task);
    setState((state) => ({
      answered:
        state.task === task ? new Set([...state.answered].filter((x) => x !== id)) : state.answered,
    }));
    showError(error);
    const left = statusOf(task);
    const isWaiting = left?.state === "needsDecision";
    if (isWaiting && !getState().open && !useAsked.getState().asking.open) show(task, before);
  }
}

export function leaveConflicts(): void {
  const { task, before } = getState();
  if (task !== null && before) {
    quiet.set(task, statusOf(task));
    void cancelTask(task);
  }
  setState({ open: false });
}
