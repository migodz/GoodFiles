// Which operations the page shows, and in which part of it.
import type {
  ItemFailure,
  OperationKind,
  OperationStatus,
  OperationStep,
  TaskId,
} from "@goodfiles/contracts";
import { isEnded } from "../operations/progress";
import { type Task, useTasks } from "../operations/tasks";

/** What an operation is called here. Quick changes, such as a new name, are not listed. */
export type Verb = "copy" | "move" | "compress" | "extract" | "delete" | "restore";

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
  restore: "restore",
};

/** `null` for an operation that the page leaves out. */
export function verbOf(kind: OperationKind, step: OperationStep = "do"): Verb | null {
  const verb = VERBS[kind] ?? null;
  // Taking back a move is a move as well; taking back anything else is quick.
  return step === "undo" && verb !== "move" ? null : verb;
}

/** What has to be decided or done about an operation, in the order in which it is shown. */
export type Problem =
  | { kind: "conflicts"; count: number }
  | { kind: "elevation"; count: number; failures: readonly ItemFailure[] }
  /** `others` have a banner of their own. */
  | { kind: "failures"; count: number; others: ReadonlySet<number> }
  | { kind: "verification"; failure: ItemFailure };

/** `mayElevate` is false when the settings forbid to ask for administrator rights. */
export function problemsOf(status: OperationStatus, mayElevate = true): Problem[] {
  const { state, openConflicts, failures, failedItems } = status;
  if (state === "needsDecision") return [{ kind: "conflicts", count: openConflicts }];
  if (state !== "partial" && state !== "failed") return [];
  const problems: Problem[] = [];
  const denied = mayElevate ? failures.filter(({ error }) => error.code === "accessDenied") : [];
  const [unverified, ...more] = failures.filter(({ error }) => error.code === "verificationFailed");
  const single = unverified && more.length === 0;
  // Of very many, only the first are known here. They are taken to be like those.
  const allDenied = denied.length > 0 && denied.length === failures.length;
  const count = allDenied ? failedItems : denied.length;
  const others = failedItems - count - (single ? 1 : 0);
  if (denied.length > 0) problems.push({ kind: "elevation", count, failures: denied });
  if (others > 0) {
    const elsewhere = new Set([...denied, ...(single ? [unverified] : [])].map(({ id }) => id));
    problems.push({ kind: "failures", count: others, others: elsewhere });
  }
  if (single) problems.push({ kind: "verification", failure: unverified });
  return problems;
}

export interface Transfers {
  /** Going on, waiting or paused, in the order in which they were started. */
  active: Task[];
  /** Has at least one problem. */
  open: Task[];
}

/** For the number in the sidebar. */
export const useActiveTransfers = (): number =>
  useTasks(({ tasks }) => transfersOf(tasks).active.length);

export function transfersOf(tasks: ReadonlyMap<TaskId, Task>): Transfers {
  const listed = [...tasks.values()].filter(
    ({ status }) => verbOf(status.operation.kind, status.step) !== null,
  );
  return {
    active: listed.filter(
      ({ status }) => !isEnded(status.state) && status.state !== "needsDecision",
    ),
    open: listed.filter(({ status }) => problemsOf(status).length > 0),
  };
}
