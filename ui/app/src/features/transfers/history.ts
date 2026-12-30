// The transfers that have ended, also those of earlier days. The host keeps them.
import type { ErrorInfo, JournalEntry } from "@goodfiles/contracts";
import { create } from "zustand";
import { call, HostError } from "../../core/bridge";
import { forgetEnded } from "../operations/tasks";

/** Read at once. */
const PART = 100;

interface History {
  /** The latest first. */
  entries: readonly JournalEntry[];
  loaded: boolean;
  /** Older ones are there. */
  more: boolean;
  error: ErrorInfo | null;
}

export const useHistory = create<History>(() => ({
  entries: [],
  loaded: false,
  more: false,
  error: null,
}));

const { getState, setState } = useHistory;
const query = { part: "transfers", limit: PART } as const;

/** The answer to an earlier question is of no use any more. */
let latest = 0;

/** Reads the newest records again, and keeps the older ones that were read before. */
export async function loadHistory(): Promise<void> {
  const own = ++latest;
  try {
    const { entries } = await call("ops.journal", { ...query, before: null });
    if (own !== latest) return;
    const known = getState();
    const last = entries.at(-1);
    const at = last ? known.entries.findIndex(({ id }) => id === last.id) : -1;
    const older = at < 0 ? [] : known.entries.slice(at + 1);
    const more = older.length > 0 ? known.more : entries.length === PART;
    setState({ entries: [...entries, ...older], loaded: true, more, error: null });
  } catch (error) {
    if (own !== latest) return;
    const info = error instanceof HostError ? error.info : { code: "internal" as const };
    setState({ loaded: true, error: info });
  }
}

let reading = false;

export async function loadOlder(): Promise<void> {
  const last = getState().entries.at(-1);
  if (!last || !getState().more || reading) return;
  reading = true;
  let isMissed = false;
  try {
    const { entries } = await call("ops.journal", { ...query, before: last.id });
    // Otherwise the end of the list is another one by now.
    if (getState().entries.at(-1)?.id === last.id) {
      setState({ entries: [...getState().entries, ...entries], more: entries.length === PART });
    } else isMissed = true;
  } finally {
    reading = false;
  }
  if (isMissed) await loadOlder();
}

/** Undoing is not affected. */
export async function clearHistory(): Promise<void> {
  await call("ops.clearTransfers");
  forgetEnded();
  await loadHistory();
}
