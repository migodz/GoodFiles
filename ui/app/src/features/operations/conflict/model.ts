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

/** The key that chooses it, which is the same in every question. */
export const KEYS: Record<Resolution, string> = {
  replace: "1",
  merge: "1",
  keepBoth: "2",
  skip: "3",
  keepNewer: "4",
};

/** In the order of their number keys. */
export function choicesOf(conflict: Conflict): readonly Resolution[] {
  switch (pairOf(conflict)) {
    case "files":
      return ["replace", "keepBoth", "skip", "keepNewer"];
    case "folders":
      return ["merge", "keepBoth", "skip"];
    default: {
      // A whole folder never goes for good.
      const isLost = conflict.existing.kind === "folder" && !conflict.replacedIsKept;
      return isLost ? ["keepBoth", "skip"] : ["replace", "keepBoth", "skip"];
    }
  }
}

/** Loses nothing, whatever the reader does next. */
export const firstChoice = (conflict: Conflict): Resolution =>
  pairOf(conflict) === "folders" ? "merge" : "keepBoth";

/** Deletes the existing file for good, which the reader has to know beforehand. */
export function isForGood(conflict: Conflict, resolution: Resolution): boolean {
  const { replacedIsKept, incoming, existing } = conflict;
  if (replacedIsKept) return false;
  if (resolution === "replace") return true;
  return resolution === "keepNewer" && existing.modifiedMs < incoming.modifiedMs;
}

/** Whether the host asks about it nevertheless when another one was answered for all others. */
export function needsOwnAnswer(
  conflict: Conflict,
  rest: Resolution,
  replaceForGood: boolean,
): boolean {
  const pair = pairOf(conflict);
  if (rest === "merge") return pair !== "folders";
  if ((rest !== "replace" && rest !== "keepNewer") || pair === "folders") return false;
  if (conflict.existing.kind === "folder" || pair === "mixed") return true;
  return !replaceForGood && !conflict.replacedIsKept;
}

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
