// Checksums are worked out in the background, also while another tab is shown.
import type { ChecksumAlgorithm, ItemRef, TaskId } from "@goodfiles/contracts";
import { create } from "zustand";
import { HostError, on } from "../../core/bridge";
import { startOperation } from "../operations/start";
import { cancelTask, useTasks, whenEnded } from "../operations/tasks";

export const ALGORITHMS: readonly { id: ChecksumAlgorithm; label: string }[] = [
  { id: "md5", label: "MD5" },
  { id: "sha1", label: "SHA-1" },
  { id: "sha256", label: "SHA-256" },
  { id: "sha512", label: "SHA-512" },
];

interface Checksums {
  values: Partial<Record<ChecksumAlgorithm, string>>;
  /** One after the other: together they would only wait for the same disk. */
  running: { task: TaskId | null; index: number } | null;
  error: HostError | null;
}

const nothing = { values: {}, running: null, error: null };

export const useChecksums = create<Checksums>(() => nothing);

const { getState, setState } = useChecksums;

/** Grows with every start and stop, so that what was stopped does not answer any more. */
let round = 0;

export async function calculate(item: ItemRef): Promise<void> {
  if (getState().running) return;
  const own = ++round;
  const current = () => own === round;
  setState({ ...nothing, running: { task: null, index: 0 } });
  // Every window hears of the checksums of all of them. A value can also arrive before the number
  // of its task is known here.
  const found = new Map<TaskId, string>();
  const algorithms = new Map<TaskId, ChecksumAlgorithm>();
  const show = () => {
    if (!current()) return;
    const values: Checksums["values"] = {};
    for (const [task, algorithm] of algorithms) {
      const value = found.get(task);
      if (value) values[algorithm] = value;
    }
    setState({ values });
  };
  const stop = on("ops.checksums", ({ task, items }) => {
    const value = items[0]?.value.toLowerCase();
    if (value) found.set(task, value);
    show();
  });
  try {
    for (const [index, { id }] of ALGORITHMS.entries()) {
      const task = await startOperation({ kind: "checksum", items: [item], algorithm: id });
      if (!current()) {
        void cancelTask(task);
        return;
      }
      algorithms.set(task, id);
      setState({ running: { task, index } });
      show();
      const { failures, state } = await whenEnded(task);
      if (!current()) return;
      if (failures[0]) throw new HostError(failures[0].error);
      if (state !== "done") break;
    }
  } catch (error) {
    const reason = error instanceof HostError ? error : new HostError({ code: "internal" });
    if (current()) setState({ error: reason });
  } finally {
    stop();
    if (current()) setState({ running: null });
  }
}

/** Keeps the values that are known already. */
export function stopChecksums(): void {
  const { running } = getState();
  round += 1;
  setState({ running: null });
  if (running?.task != null) void cancelTask(running.task);
}

export function clearChecksums(): void {
  stopChecksums();
  setState(nothing);
}

/** From 0 to 1 over all of them, `null` while nothing is going on. */
export function useChecksumProgress(): number | null {
  const running = useChecksums((state) => state.running);
  const status = useTasks(({ tasks }) =>
    running?.task == null ? undefined : tasks.get(running.task)?.status,
  );
  if (!running) return null;
  const { doneBytes = 0, totalBytes = 0 } = status ?? {};
  const part = totalBytes > 0 ? Math.min(doneBytes / totalBytes, 1) : 0;
  return (running.index + part) / ALGORITHMS.length;
}
