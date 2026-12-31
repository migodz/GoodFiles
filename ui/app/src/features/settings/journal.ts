// The activity: what was changed, newest first, and how to take single changes back.
import type { JournalEntry, OperationStatus } from "@goodfiles/contracts";
import type { MessageValues } from "@goodfiles/i18n";
import { useCallback, useEffect, useRef, useState } from "react";
import { create } from "zustand";
import { call, HostError, on } from "../../core/bridge";
import { showError } from "../../core/notice";
import { nameOf } from "./paths";

const PAGE = 50;

/** What the notice said when it was done. `folderName` tells what a folder is called. */
export function describe(
  { operation, items }: Pick<JournalEntry, "operation" | "items">,
  folderName: (path: string) => string,
): { key: string; values: MessageValues } {
  const { kind, target, sample } = operation;
  const say = (key: string, values: MessageValues) => ({ key: `settings.activity.${key}`, values });
  const count = { count: items };
  const name = items === 1 ? sample : null;
  const folder = target === null ? null : folderName(target);
  const other = say("other", count);
  const into = (one: string, many: string) => {
    if (folder === null) return other;
    return name === null ? say(many, { ...count, folder }) : say(one, { name, folder });
  };
  const named = (key: string, called: string | null) =>
    called === null ? other : say(key, { name: called });
  switch (kind) {
    case "move":
      return into("movedOne", "moved");
    case "copy":
      return into("copiedOne", "copied");
    case "arrange":
      return say("organized", count);
    case "rename":
      return name === null ? say("renamed", count) : say("renamedOne", { name });
    case "recycle":
      return name === null ? say("recycled", count) : say("recycledOne", { name });
    case "deletePermanently":
    case "purge":
      return say("deleted", count);
    case "create":
      return named("created", sample);
    case "compress":
      return named("compressed", target === null ? sample : nameOf(target));
    case "extract":
      return folder === null ? other : say("extracted", { folder });
    case "restore":
      return say("restored", count);
    case "synchronise":
      return say("synced", count);
    case "setAttributes":
      return say("attributes", count);
    case "checksum":
    case "compare":
      // They change nothing.
      return other;
    default:
      return kind satisfies never;
  }
}

export const ENDED: ReadonlySet<OperationStatus["state"]> = new Set([
  "done",
  "partial",
  "failed",
  "cancelled",
]);

/** Answers when the change is taken back, or when that has failed. */
export function undoEntry(entry: string): Promise<OperationStatus> {
  return new Promise((resolve, reject) => {
    let task: number | null = null;
    // The end can be told before the answer says which task it is.
    const ended = new Map<number, OperationStatus>();
    const look = () => {
      const status = task === null ? undefined : ended.get(task);
      if (!status) return;
      stop();
      resolve(status);
    };
    const stop = on("ops.statusChanged", (status) => {
      if (!ENDED.has(status.state)) return;
      ended.set(status.task, status);
      look();
    });
    call("ops.undoEntry", { entry }).then(
      (started) => {
        task = started.task;
        look();
      },
      (error) => {
        stop();
        reject(error);
      },
    );
  });
}

interface Changes {
  /** Entries that are being taken back, also while the page is not open. */
  undoing: ReadonlySet<string>;
  /** Those that were taken back since they were read. */
  undone: ReadonlySet<string>;
  /** Another number once the journal was cleared. */
  cleared: number;
}

export const useChanges = create<Changes>(() => ({
  undoing: new Set(),
  undone: new Set(),
  cleared: 0,
}));

export async function takeBack({ id, canUndo }: JournalEntry): Promise<void> {
  const { undoing, undone } = useChanges.getState();
  if (!canUndo || undoing.has(id) || undone.has(id)) return;
  useChanges.setState({ undoing: new Set([...undoing, id]) });
  try {
    const { state, failures } = await undoEntry(id);
    if (state === "done") useChanges.setState((now) => ({ undone: new Set([...now.undone, id]) }));
    else if (state !== "cancelled") {
      showError(new HostError(failures[0] ?? { code: "internal" }));
    }
  } catch (error) {
    showError(error);
  }
  useChanges.setState((now) => ({
    undoing: new Set([...now.undoing].filter((each) => each !== id)),
  }));
}

export async function clearJournal(): Promise<void> {
  await call("ops.clearJournal");
  useChanges.setState(({ cleared }) => ({ undone: new Set(), cleared: cleared + 1 }));
}

interface JournalState {
  entries: readonly JournalEntry[];
  /** `more` waits for `read`, `end` has everything. */
  state: "reading" | "more" | "end" | "failed";
  /** Message that says why it could not be read. Stays while that is tried again. */
  reason: string | null;
}

export function useJournal() {
  const [journal, setJournal] = useState<JournalState>({
    entries: [],
    state: "more",
    reason: null,
  });
  const latest = useRef(journal);
  /** Another number when an answer that is still to come is of no use any more. */
  const turn = useRef(0);
  const cleared = useChanges((state) => state.cleared);

  /** Reads the next entries. */
  const read = useCallback(async (from: readonly JournalEntry[] = latest.current.entries) => {
    const own = turn.current;
    const change = (changed: Partial<JournalState>) => {
      if (own !== turn.current) return;
      latest.current = { ...latest.current, ...changed };
      setJournal(latest.current);
    };
    change({ state: "reading" });
    try {
      const before = from.at(-1)?.id ?? null;
      const { entries } = await call("ops.journal", { limit: PAGE, automatedOnly: false, before });
      const state = entries.length < PAGE ? "end" : "more";
      change({ entries: [...from, ...entries], state, reason: null });
    } catch (error) {
      const code = error instanceof HostError ? error.info.code : "internal";
      change({ entries: from, state: "failed", reason: `error.${code}` });
    }
  }, []);
  const readMore = useCallback(async () => {
    const { state } = latest.current;
    if (state === "more" || state === "failed") await read();
  }, [read]);

  // biome-ignore lint/correctness/useExhaustiveDependencies: what was read is gone when cleared
  useEffect(() => {
    void read([]);
    return () => {
      turn.current += 1;
    };
  }, [read, cleared]);
  return { ...journal, read: readMore };
}
