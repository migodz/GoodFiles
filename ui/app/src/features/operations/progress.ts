// How far an operation is, made steady enough to read: the percentage never goes back, and
// the remaining time counts down instead of jumping with every change of the speed.
import type { OperationState, OperationStatus, SpeedPoint } from "@goodfiles/contracts";

/** The curve has one point for each of these parts of the work. */
export const CURVE_STEPS = 72;

const SECOND = 1000;
const MINUTE = 60 * SECOND;
const HOUR = 60 * MINUTE;

/** An estimate that differs less from the time shown only corrects it. */
const STEADY = 0.2;
/** One that differs more counts after so many in a row, because a single one is often noise. */
const LASTING = 3;
/** A time that is longer by less than this is not worth a change. */
const LONGER = 0.25;
/** How long a coarse time stays after the estimate jumped. */
const COARSE_MS = 5 * SECOND;

export interface Remaining {
  /** At the time `atMs`. */
  ms: number;
  atMs: number;
  /** Until then the estimate is not reliable enough for an exact time. */
  coarseUntilMs: number;
  /** How many estimates in a row have differed much. */
  off: number;
  /** What is written. It does not go back and forth when the time is close to a limit. */
  shown: TimeLeft;
}

export interface Progress {
  /** From 0 to 1; `null` while nobody knows how much there is to do. */
  fraction: number | null;
  /** Speed at each step of the work, `undefined` where it was not seen. */
  curve: readonly (number | undefined)[];
  remaining: Remaining | null;
}

const ENDED: ReadonlySet<OperationState> = new Set(["done", "partial", "failed", "cancelled"]);
export const isEnded = (state: OperationState): boolean => ENDED.has(state);

function fractionOf(status: OperationStatus): number | null {
  if (status.state === "done") return 1;
  const { doneBytes, totalBytes, doneItems, totalItems, state } = status;
  if (state === "queued" || state === "preparing") return null;
  if (totalBytes > 0) return Math.min(doneBytes / totalBytes, 1);
  return totalItems > 0 ? Math.min(doneItems / totalItems, 1) : null;
}

function nextRemaining(
  before: Remaining | null,
  estimate: number | null,
  nowMs: number,
): Remaining | null {
  if (estimate === null) return null;
  if (!before) {
    return {
      ms: estimate,
      atMs: nowMs,
      coarseUntilMs: 0,
      off: 0,
      shown: timeLeft(estimate, false),
    };
  }
  if (nowMs - before.atMs < SECOND) return before;
  const expected = Math.max(before.ms - (nowMs - before.atMs), 0);
  const change = estimate - expected;
  // A few seconds more or less mean little near the end.
  const isNear = Math.abs(change) <= Math.max(expected * STEADY, 2 * SECOND);
  const off = isNear ? 0 : before.off + 1;
  const small = off < LASTING;
  const ms = expected + change * (isNear ? 0.2 : small ? 0.05 : 0.6);
  const coarseUntilMs = small ? before.coarseUntilMs : nowMs + COARSE_MS;
  const next = timeLeft(ms, nowMs < coarseUntilMs);
  // A longer time only once it is clearly longer.
  const isLonger = msOf(next) > msOf(before.shown);
  const shown = isLonger && ms <= msOf(before.shown) * (1 + LONGER) ? before.shown : next;
  return { ms, atMs: nowMs, coarseUntilMs, off, shown };
}

const stepOf = (fraction: number) => Math.min(Math.floor(fraction * CURVE_STEPS), CURVE_STEPS - 1);

/** What to show after a new status. `before` is `undefined` for a new attempt. */
export function advance(
  before: Progress | undefined,
  status: OperationStatus,
  nowMs: number,
): Progress {
  const known = fractionOf(status);
  const earlier = before?.fraction ?? null;
  const fraction = known === null ? earlier : earlier === null ? known : Math.max(known, earlier);
  const runs = status.state === "running" || status.state === "verifying";
  let curve = before?.curve ?? [];
  if (runs && fraction !== null && status.bytesPerSecond > 0) {
    const step = stepOf(fraction);
    const seen = curve[step];
    curve = Array.from({ length: Math.max(curve.length, step + 1) }, (_, i) =>
      i === step
        ? seen === undefined
          ? status.bytesPerSecond
          : (seen + status.bytesPerSecond) / 2
        : curve[i],
    );
  }
  return {
    fraction,
    curve,
    remaining: runs ? nextRemaining(before?.remaining ?? null, status.remainingMs, nowMs) : null,
  };
}

/** Adds the speeds from before this window followed the operation. */
export function withHistory(
  progress: Progress,
  points: readonly SpeedPoint[],
  totalBytes: number,
): Progress {
  if (totalBytes <= 0 || points.length === 0) return progress;
  const curve = [...progress.curve];
  for (const { doneBytes, bytesPerSecond } of points) {
    curve[stepOf(doneBytes / totalBytes)] ??= bytesPerSecond;
  }
  // Without holes, which some array functions leave out.
  return { ...progress, curve: Array.from(curve) };
}

export interface TimeLeft {
  unit: "seconds" | "minutes" | "hours";
  count: number;
}

const UNITS = { seconds: SECOND, minutes: MINUTE, hours: HOUR };
const msOf = ({ unit, count }: TimeLeft) => count * UNITS[unit];

/** Rounded up. In wider steps while the estimate is not reliable. */
export function timeLeft(ms: number, coarse: boolean): TimeLeft {
  const up = (value: number, step: number) => Math.max(Math.ceil(value / step) * step, step);
  if (ms <= 55 * SECOND) {
    const seconds = ms / SECOND;
    return { unit: "seconds", count: up(seconds, coarse || seconds > 10 ? 5 : 1) };
  }
  if (ms <= 55 * MINUTE) {
    const minutes = ms / MINUTE;
    return { unit: "minutes", count: up(minutes, coarse && minutes > 5 ? 5 : 1) };
  }
  return { unit: "hours", count: up(ms / HOUR, 1) };
}

/** Whole percent; 100 only when everything is done. */
export const percentOf = (fraction: number): number => Math.floor(fraction * 100 + 1e-9);
