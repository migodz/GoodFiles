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
   * What the slow end looks like: the 95th percentile, the share of late frames in %, or the
   * number of samples with missing rows.
   */
  slowBefore: number;
  slowAfter: number;
  worse: boolean;
}

/** More samples than a busy computer spoils by chance. */
const FEW = 3;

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
 * - In any other measure, the 95th percentile is more than 50% and 2 ms slower. At least three
 *   samples must be that slow, so that single outliers do not count.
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
        return isFrames ? share(of, median * 1.5) * 100 : percentile(of, 0.95);
      };
      const [slowBefore, slowAfter] = [slow(old), slow(values)];
      const limit = isFrames ? median * 1.5 : slowBefore * 1.5 + 2;
      const tail = isMissing
        ? slowAfter > Math.max(FEW, slowBefore * 2)
        : values.filter((value) => value > limit).length >= FEW &&
          slowAfter > (isFrames ? Math.max(slowBefore * 1.5, slowBefore + 3) : limit);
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

/**
 * Joins two comparisons of the same builds, each with its own samples. Something is worse when
 * both say so: with a few starts and many measures, one of them looks worse by chance now and
 * then, but hardly the same one twice. Shows the second numbers for what was worse at first.
 */
export function confirm(first: readonly Change[], second: readonly Change[]): Change[] {
  return first.map((change) => {
    if (!change.worse) return change;
    // Without the measure in the other build nothing says that the change was chance.
    return second.find(({ name }) => name === change.name) ?? change;
  });
}
