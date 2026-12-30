import type { Conflict, OperationKind, OperationStatus, Resolution } from "@goodfiles/contracts";

/** The items leave their place, or come out of the recycle bin. */
const MOVES = new Set<OperationKind>(["move", "arrange", "restore", "rename"]);

export const isMove = ({ operation, step }: OperationStatus): boolean =>
  MOVES.has(operation.kind) || step === "undo";

export type Pair = "files" | "folders" | "mixed";

export function pairOf({ incoming, existing }: Conflict): Pair {
  const folders = [incoming, existing].filter(({ kind }) => kind === "folder").length;
  return folders === 0 ? "files" : folders === 2 ? "folders" : "mixed";
}

/** In the order of their number keys. */
const CHOICES: Record<Pair, readonly Resolution[]> = {
  files: ["replace", "keepBoth", "skip", "keepNewer"],
  folders: ["merge", "keepBoth", "skip"],
  // A file never takes the place of a whole folder, nor the other way round.
  mixed: ["keepBoth", "skip"],
};

export const choicesOf = (conflict: Conflict): readonly Resolution[] => CHOICES[pairOf(conflict)];

/** Loses nothing, whatever the reader does next. */
export const firstChoice = (conflict: Conflict): Resolution =>
  pairOf(conflict) === "folders" ? "merge" : "keepBoth";

/** Replacing it deletes the existing file for good, which the reader has to know beforehand. */
export const isForGood = ({ replacedIsKept }: Conflict, resolution: Resolution): boolean =>
  !replacedIsKept && (resolution === "replace" || resolution === "keepNewer");

export interface Question {
  conflict: Conflict;
  /** Counted from 1, together with those that were answered before. */
  index: number;
  total: number;
}

/** The next one that has no answer yet. `null` also while the host has more of them to tell. */
export function questionOf(
  { conflicts, openConflicts }: OperationStatus,
  answered: ReadonlySet<number>,
): Question | null {
  const conflict = conflicts.find(({ id }) => !answered.has(id));
  if (!conflict) return null;
  // Answered, but the host has not taken note of it yet.
  const pending = conflicts.filter(({ id }) => answered.has(id)).length;
  return {
    conflict,
    index: answered.size + 1,
    total: answered.size + Math.max(openConflicts - pending, 1),
  };
}

/** Whether something is left to answer, now or as soon as the host tells it. */
export function hasQuestions(status: OperationStatus, answered: ReadonlySet<number>): boolean {
  const pending = status.conflicts.filter(({ id }) => answered.has(id)).length;
  return status.state !== "cancelled" && status.openConflicts > pending;
}
