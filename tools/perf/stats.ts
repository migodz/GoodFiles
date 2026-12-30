/** Values of one measurement: milliseconds, MB for memory, or pixels for missing rows. */
export type Samples = Record<string, number[]>;

export function percentile(values: readonly number[], p: number): number {
  const sorted = values.toSorted((a, b) => a - b);
  const at = Math.min(sorted.length - 1, Math.max(0, Math.ceil(p * sorted.length) - 1));
  return sorted[at] ?? Number.NaN;
}

export interface Budget {
  /** Percentile that must stay within the limit. */
  p: number;
  limit: number;
}

/**
 * Limits on the reference computer, explained in docs/architecture/performance.md. Only an
 * acceptance run there checks them; elsewhere two builds are compared with each other.
 */
export const budgets: Record<string, Budget> = {
  "start: usable": { p: 0.95, limit: 800 },
  "folder of 1,000: first screen": { p: 0.95, limit: 50 },
  "folder of 100,000: first screen": { p: 0.95, limit: 150 },
  "key to picture": { p: 0.95, limit: 20 },
  "select all": { p: 0.95, limit: 20 },
  "scroll: frame interval": { p: 0.99, limit: 8.5 },
  "scroll bar: frame interval": { p: 0.99, limit: 8.5 },
  "key to picture while indexing": { p: 0.95, limit: 20 },
  "scroll while indexing: frame interval": { p: 0.99, limit: 8.5 },
  "scroll bar at rest: longest frame": { p: 0.99, limit: 8.5 },
  "scroll: missing rows": { p: 1, limit: 0 },
  "scroll bar: missing rows": { p: 1, limit: 0 },
  memory: { p: 0.95, limit: 300 },
};

export interface Change {
  name: string;
  before: number;
  after: number;
  /**
   * What the slow end looks like: the mean of the slowest tenth, the share of late frames in
   * %, or the number of samples with missing rows.
   */
  slowBefore: number;
  slowAfter: number;
  worse: boolean;
}

/** More samples than a busy computer spoils by chance. */
const FEW = 3;

/** Standard errors by which a share must grow. 4 points of 60 samples are only two or three. */
const CHANCE = 2.5;

/**
 * Mean of the slowest tenth. The 95th percentile is no steady measure when about one sample in
 * twenty waits for the next frame, as key presses do: it is then sometimes a usual value and
 * sometimes a slow one, with the same build. The slowest sample of all is left out, because one
 * stop of the computer would decide the mean, for or against the build that it happens in.
 */
function slowest(values: readonly number[]): number {
  const skip = values.length > 1 ? 1 : 0;
  const tail = values.toSorted((a, b) => b - a).slice(skip, skip + Math.ceil(values.length / 10));
  return tail.reduce((sum, value) => sum + value, 0) / tail.length;
}

/**
 * Compares two builds measured in turns on one computer. A build is worse when one of these
 * is true:
 *
 * - The median is more than 15% and 2 ms slower, and most samples are slower than the other
 *   build's median. Work per frame counts from 0.5 ms: a display with 60 Hz shows no late
 *   frame before the work has tripled.
 * - Of the frames, 3 percentage points more and half as many again come late, which means
 *   after more than 1.5 times the other build's median interval.
 * - Rows are missing in more than three samples, and in more than twice as many as in the other
 *   build. None may be missing, but a computer that stops for a moment misses some as well.
 * - In any other measure, the mean of the slowest tenth, not counting the slowest sample, is more
 *   than 50% and 2 ms slower, or 4 percentage points more of the samples and half as many again
 *   are that much slower than the other build's median. With few samples it takes more points,
 *   so that chance does not explain them. At least three samples must be that slow.
 * - It lacks a measure that the other build has: a broken timing point must not pass.
 */
export function compare(before: Samples, after: Samples): Change[] {
  return Object.entries(before)
    .filter(([, old]) => old.length > 0)
    .map(([name, old]) => {
      const values = after[name] ?? [];
      const median = percentile(old, 0.5);
      const now = percentile(values, 0.5);
      const share = (of: readonly number[], limit: number) =>
        of.filter((value) => value > limit).length / of.length;
      const least = name.endsWith("work per frame") ? 0.5 : 2;
      const slower = now > median * 1.15 && now - median > least && share(values, median) >= 0.8;

      const isFrames = name.endsWith("frame interval");
      const isMissing = name.endsWith("missing rows");
      const slow = (of: readonly number[]) => {
        if (isMissing) return of.filter((value) => value > 0).length;
        return isFrames ? share(of, median * 1.5) * 100 : slowest(of);
      };
      const [slowBefore, slowAfter] = [slow(old), slow(values)];
      const few = (limit: number) => values.filter((value) => value > limit).length < FEW;
      /** More samples above `limit`: `points` percentage points and half as many again. */
      const more = (limit: number, points: number) => {
        const [was, is] = [share(old, limit) * 100, share(values, limit) * 100];
        return !few(limit) && is > Math.max(was * 1.5, was + points);
      };
      /** The same, but by more than chance explains. */
      const oftener = (limit: number) => {
        const both = share([...old, ...values], limit);
        const error = Math.sqrt(both * (1 - both) * (1 / old.length + 1 / values.length));
        return more(limit, Math.max(4, CHANCE * error * 100));
      };
      const later = slowBefore * 1.5 + 2;
      const tail = isMissing
        ? slowAfter > Math.max(FEW, slowBefore * 2)
        : isFrames
          ? more(median * 1.5, 3)
          : (!few(later) && slowAfter > later) || oftener(median * 1.5 + 2);
      return {
        name,
        before: median,
        after: now,
        slowBefore,
        slowAfter,
        worse: values.length === 0 || slower || tail,
      };
    });
}

export interface Verdict {
  /** The comparison of all samples. */
  changes: Change[];
  /** Names of what seemed worse at first, so that it was measured again. */
  suspects: string[];
  /** Names of what is worse. */
  worse: string[];
}

/**
 * Compares two builds, and measures again before it calls one worse. The share of key presses
 * that wait for the next frame differs from start to start by more than chance explains, so ten
 * starts of the same build are sometimes "worse" than ten others. `measureAgain` gets the first
 * comparison and adds samples to both builds for the named measures; all samples together then
 * decide. A measure that seems worse only in the second comparison is shown, but does not count,
 * unless the first one could not compare it.
 */
export async function judge(
  before: Samples,
  after: Samples,
  measureAgain: (names: string[], first: Change[]) => Promise<void>,
): Promise<Verdict> {
  const names = (changes: Change[]) => changes.filter(({ worse }) => worse).map(({ name }) => name);
  const first = compare(before, after);
  const suspects = names(first);
  if (suspects.length === 0) return { changes: first, suspects, worse: [] };
  const passed = new Set(first.filter(({ worse }) => !worse).map(({ name }) => name));
  await measureAgain(suspects, first);
  const changes = compare(before, after);
  return { changes, suspects, worse: names(changes).filter((name) => !passed.has(name)) };
}

/** The two kinds of starts: `round` for most measures, `rows` for what a long list needs. */
export interface Parts {
  round: boolean;
  rows: boolean;
}

/** The starts that measure `names`. */
export function partsFor(names: readonly string[]): Parts {
  const ofRows = (name: string) =>
    name.startsWith("scroll bar at rest") || name.endsWith("missing rows");
  return { round: !names.every(ofRows), rows: names.some(ofRows) };
}
