// Which operation is asked about, and what was answered.
import type { Conflict, OperationStatus, Resolution, TaskId } from "@goodfiles/contracts";
import { create } from "zustand";
import { call } from "../../../core/bridge";
import { activeTab, placeOf } from "../../../core/navigation";
import { notify, showError } from "../../../core/notice";
import { askNext, useAsked, waitForDialog } from "../ask";
import { hasGoneOn, moment } from "../attention";
import { shortName } from "../short-name";
import { cancelTask, useTasks } from "../tasks";
import { hasQuestions, isForGood, isMove, needsOwnAnswer } from "./model";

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

const statusOf = (task: TaskId) => useTasks.getState().tasks.get(task)?.status;

/** What the host asks about. An answer changes that, whatever else a status tells. */
const questionsOf = (status: OperationStatus | undefined): string =>
  `${status?.openConflicts} ${status?.conflicts.map(({ id }) => id)}`;

/**
 * Answered as a whole or given up, with the questions of that moment. Not asked about again until
 * the host has taken the answer and says what is left, which it can do before it replies.
 */
const quiet = new Map<TaskId, { questions: string; sending: boolean }>();
const isAnswered = (task: TaskId, status: OperationStatus): boolean => {
  const silent = quiet.get(task);
  return silent !== undefined && (silent.sending || silent.questions === questionsOf(status));
};

function show(task: TaskId, before: boolean): void {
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
function look(): void {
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
    if (hasGoneOn(since) || isAnswered(task, status)) continue;
    if (!hasQuestions(status, task === shown ? answered : new Set())) continue;
    show(task, true);
    return;
  }
}

export function watchConflicts(): void {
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

/** Names that were found taken when something had been written, or the reader had gone on. */
function tellLate(): void {
  const { tasks, own } = useTasks.getState();
  for (const [task, since] of own) {
    const status = tasks.get(task)?.status;
    if (status?.state !== "needsDecision") {
      told.delete(task);
      continue;
    }
    if (told.has(task) || isAnswered(task, status)) continue;
    // The dialog asks about them, now or in a moment.
    if (!status.hasChanges && !hasGoneOn(since)) continue;
    if (getState().open && getState().task === task) continue;
    told.add(task);
    if (placeOf(activeTab()).kind === "transfers") continue;
    const { sample } = status.operation;
    const text = isMove(status) ? "operations.conflict.foundMove" : "operations.conflict.found";
    notify({
      kind: "error",
      text,
      values: { name: shortName(sample ?? ""), count: status.openConflicts },
      action: { text: "operations.conflict.review", run: () => reviewConflicts(task) },
    });
  }
}

/**
 * With `rest`, all others get the same answer. Those that would be deleted for good only when
 * this one says so, too. Otherwise the host asks about them.
 */
export async function decide(
  conflict: Conflict,
  resolution: Resolution,
  rest: boolean,
): Promise<void> {
  const since = moment();
  const { task, answered, before } = getState();
  if (task === null) return;
  const status = statusOf(task);
  const { id } = conflict;
  const questions = questionsOf(status);
  if (rest) quiet.set(task, { questions, sending: true });
  const replaceForGood = rest && isForGood(conflict, resolution);
  // The host still asks about some of the others, which come next.
  const settled = (status?.conflicts ?? []).filter(
    (each) => rest && !answered.has(each.id) && !needsOwnAnswer(each, resolution, replaceForGood),
  );
  const added = new Set([id, ...settled.map((each) => each.id)]);
  const now = new Set([...answered, ...added]);
  const isLeft = status?.conflicts.some((each) => !now.has(each.id));
  const goesOn = rest ? isLeft === true : status !== undefined && hasQuestions(status, now);
  setState({ answered: now, open: goesOn });
  try {
    await call("ops.resolve", {
      task,
      decisions: [{ conflict: id, resolution }],
      rest: rest ? resolution : null,
      replaceForGood,
    });
    if (rest) {
      quiet.set(task, { questions, sending: false });
      // What is left is another question, also for someone who was told of the first ones.
      told.delete(task);
      look();
      tellLate();
    }
  } catch (error) {
    quiet.delete(task);
    setState((state) => ({
      answered:
        state.task === task
          ? new Set([...state.answered].filter((x) => !added.has(x)))
          : state.answered,
    }));
    showError(error);
    const left = statusOf(task);
    const isWaiting = left?.state === "needsDecision";
    if (!isWaiting || getState().open || useAsked.getState().asking.open) return;
    if (!hasGoneOn(since)) return show(task, before);
    told.delete(task);
    tellLate();
  }
}

export function leaveConflicts(): void {
  const { task, before } = getState();
  if (task !== null && before) {
    quiet.set(task, { questions: questionsOf(statusOf(task)), sending: false });
    void cancelTask(task);
  }
  setState({ open: false });
}
