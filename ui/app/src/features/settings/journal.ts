// The activity: what was changed, newest first, and how to take single changes back.
import type { JournalEntry, OperationStatus } from "@goodfiles/contracts";
import type { MessageValues } from "@goodfiles/i18n";
import { useCallback, useEffect, useRef, useState } from "react";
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

export interface JournalState {
  entries: readonly JournalEntry[];
  /** `more` waits for `read`, `end` has everything. */
  state: "reading" | "more" | "end" | "failed";
  /** Message that says why it could not be read. Stays while that is tried again. */
  reason: string | null;
  undoing: ReadonlySet<string>;
}

export function useJournal() {
  const [journal, setJournal] = useState<JournalState>({
    entries: [],
    state: "more",
    reason: null,
    undoing: new Set(),
  });
  const latest = useRef(journal);
  const gone = useRef(false);
  const change = useCallback((changed: Partial<JournalState>) => {
    latest.current = { ...latest.current, ...changed };
    if (!gone.current) setJournal(latest.current);
  }, []);

  /** Reads the next entries. */
  const read = useCallback(async () => {
    const { state, entries } = latest.current;
    if (state === "reading" || state === "end") return;
    change({ state: "reading" });
    try {
      const before = entries.at(-1)?.id ?? null;
      const found = await call("ops.journal", { limit: PAGE, automatedOnly: false, before });
      change({
        entries: [...latest.current.entries, ...found.entries],
        state: found.entries.length < PAGE ? "end" : "more",
        reason: null,
      });
    } catch (error) {
      const code = error instanceof HostError ? error.info.code : "internal";
      change({ state: "failed", reason: `error.${code}` });
    }
  }, [change]);

  const undo = useCallback(
    async (entry: JournalEntry) => {
      const { id } = entry;
      if (!entry.canUndo || latest.current.undoing.has(id)) return;
      change({ undoing: new Set([...latest.current.undoing, id]) });
      try {
        const { state, failures } = await undoEntry(id);
        if (state === "done") {
          const undone = { undone: true, canUndo: false };
          change({
            entries: latest.current.entries.map((each) =>
              each.id === id ? { ...each, ...undone } : each,
            ),
          });
        } else if (state !== "cancelled") {
          showError(new HostError(failures[0] ?? { code: "internal" }));
        }
      } catch (error) {
        showError(error);
      }
      change({ undoing: new Set([...latest.current.undoing].filter((each) => each !== id)) });
    },
    [change],
  );

  useEffect(() => {
    gone.current = false;
    void read();
    return () => {
      gone.current = true;
    };
  }, [read]);
  return { ...journal, read, undo };
}
