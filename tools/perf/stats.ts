/** Values of one measurement: milliseconds, or MB for memory. */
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
  memory: { p: 0.95, limit: 300 },
};

export interface Change {
  name: string;
  before: number;
  after: number;
  /** What the slow end looks like: the 95th percentile, or the share of late frames in %. */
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
 *   build's median.
 * - Of the frames, 3 percentage points more and half as many again come late, which means
 *   after more than 1.5 times the other build's median interval.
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
      const slower = now > median * 1.15 && now - median > 2 && share(values, median) >= 0.8;

      const isFrames = name.endsWith("frame interval");
      const slow = (of: readonly number[]) =>
        isFrames ? share(of, median * 1.5) * 100 : percentile(of, 0.95);
      const [slowBefore, slowAfter] = [slow(old), slow(values)];
      const limit = isFrames ? median * 1.5 : slowBefore * 1.5 + 2;
      const tail =
        values.filter((value) => value > limit).length >= FEW &&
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
