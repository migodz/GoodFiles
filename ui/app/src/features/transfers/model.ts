// Which operations the page shows, and in which part of it.
import type { ErrorInfo, OperationKind, OperationStatus, TaskId } from "@goodfiles/contracts";
import { isEnded } from "../operations/progress";
import type { Task } from "../operations/tasks";

/** What an operation is called here. Quick changes, such as a new name, are not listed. */
export type Verb = "copy" | "move" | "compress" | "extract" | "delete";

const VERBS: Partial<Record<OperationKind, Verb>> = {
  copy: "copy",
  synchronise: "copy",
  move: "move",
  arrange: "move",
  compress: "compress",
  extract: "extract",
  recycle: "delete",
  deletePermanently: "delete",
  purge: "delete",
};

/** `null` for an operation that the page leaves out. */
export function verbOf({ operation, step }: OperationStatus): Verb | null {
  const verb = VERBS[operation.kind] ?? null;
  // Taking back a move is a move as well; taking back anything else is quick.
  return step === "undo" && verb !== "move" ? null : verb;
}

/** What has to be decided or done about an operation, in the order in which it is shown. */
export type Problem =
  | { kind: "conflicts"; count: number }
  | { kind: "elevation"; count: number }
  | { kind: "failures"; count: number }
  | { kind: "verification"; name: string };

const nameOf = ({ path }: ErrorInfo) => path?.split("\\").filter(Boolean).at(-1) ?? "";

export function problemsOf(status: OperationStatus): Problem[] {
  const { state, conflicts, failures, failedItems } = status;
  if (state === "needsDecision") return [{ kind: "conflicts", count: conflicts.length }];
  if (state !== "partial" && state !== "failed") return [];
  const problems: Problem[] = [];
  const denied = failures.filter(({ code }) => code === "accessDenied").length;
  const [unverified, ...more] = failures.filter(({ code }) => code === "verificationFailed");
  const single = unverified && more.length === 0;
  const others = failedItems - denied - (single ? 1 : 0);
  if (denied > 0) problems.push({ kind: "elevation", count: denied });
  if (others > 0) problems.push({ kind: "failures", count: others });
  if (single) problems.push({ kind: "verification", name: nameOf(unverified) });
  return problems;
}

export interface Transfers {
  /** Going on, waiting or paused, in the order in which they were started. */
  active: Task[];
  /** Has at least one problem. */
  open: Task[];
  /** Ended, the latest first. */
  records: Task[];
}

export function transfersOf(tasks: ReadonlyMap<TaskId, Task>): Transfers {
  const listed = [...tasks.values()].filter(({ status }) => verbOf(status) !== null);
  return {
    active: listed.filter(
      ({ status }) => !isEnded(status.state) && status.state !== "needsDecision",
    ),
    open: listed.filter(({ status }) => problemsOf(status).length > 0),
    records: listed
      .filter(({ status }) => isEnded(status.state))
      .toReversed()
      .toSorted((a, b) => (b.endedMs ?? 0) - (a.endedMs ?? 0)),
  };
}
