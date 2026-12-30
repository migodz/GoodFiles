// Looks for names that are not allowed or taken, without holding up the interface.
import type { RenameChange } from "@goodfiles/contracts";
import { call } from "../../core/bridge";
import { problemOf } from "./rules";
import { type Mark, newNameOf, type Session, type SessionStore, sourceOf } from "./session";

/** The interface can draw a frame after so much work. */
const SLICE_MS = 5;

export interface Checked {
  marks: ReadonlyMap<number, Mark>;
  /** Rows of items that are not there any more. */
  gone: ReadonlySet<number>;
  changes: readonly RenameChange[];
}

const pause = () => new Promise((resolve) => setTimeout(resolve));

/** `null` when `isCurrent` says that the names have changed meanwhile. */
async function check(session: Session, isCurrent: () => boolean): Promise<Checked | null> {
  const marks = new Map<number, Mark>();
  const changes: RenameChange[] = [];
  const rows: number[] = [];
  let started = performance.now();
  for (const [row, { name, item, path }] of session.items.entries()) {
    if (performance.now() - started > SLICE_MS) {
      await pause();
      if (!isCurrent()) return null;
      started = performance.now();
    }
    if (!session.chosen[row]) continue;
    const next = newNameOf(session, row);
    if (next.text === name) continue;
    // The host cannot be told such a name.
    if (!path.isWellFormed() || !next.text.isWellFormed()) {
      marks.set(row, "unreadable");
      continue;
    }
    const problem = problemOf(sourceOf(session, row), next);
    if (problem) marks.set(row, problem);
    changes.push({ item, newName: next.text });
    rows.push(row);
  }
  const gone = new Set<number>();
  if (changes.length > 0) {
    const { problems } = await call("ops.checkRename", { changes });
    if (!isCurrent()) return null;
    problems.forEach((problem, i) => {
      const row = rows[i];
      if (!problem || row === undefined) return;
      if (problem.code === "notFound") gone.add(row);
      else if (!marks.has(row)) marks.set(row, MARKS[problem.code] ?? `error.${problem.code}`);
    });
  }
  return { marks, gone, changes };
}

const MARKS: Partial<Record<string, Mark>> = {
  alreadyExists: "taken",
  invalidName: "characters",
};

type Names = Pick<Session, "items" | "chosen" | "rules">;
const sameNames = (a: Names, b: Names) =>
  a.items === b.items && a.chosen === b.chosen && a.rules === b.rules;

/**
 * Checks the names whenever they change. The host is asked once at a time; what changes
 * meanwhile is checked afterwards, so that it always ends with the last names.
 */
export function followNames(store: SessionStore, failed: (error: unknown) => void) {
  let done: { names: Session; result: Checked } | null = null;
  let running: Promise<void> | null = null;
  let stopped = false;

  const run = async () => {
    while (!stopped) {
      const names = store.getState();
      if (done && sameNames(done.names, names)) return;
      const isCurrent = () => !stopped && sameNames(names, store.getState());
      const result = await check(names, isCurrent);
      if (!result) continue;
      done = { names, result };
      store.setState({ marks: result.marks, changes: result.changes.length });
    }
  };
  const start = (): Promise<void> => {
    running ??= run().finally(() => {
      running = null;
    });
    return running;
  };
  const stop = store.subscribe((now, before) => {
    if (!sameNames(now, before)) start().catch(failed);
  });
  start().catch(failed);
  return {
    /** Checks once more, because files can change by themselves. */
    async again(): Promise<Checked | null> {
      await running;
      done = null;
      await start();
      return (done as { result: Checked } | null)?.result ?? null;
    },
    stop() {
      stopped = true;
      stop();
    },
  };
}
export type NameCheck = ReturnType<typeof followNames>;
