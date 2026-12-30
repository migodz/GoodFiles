/** Values of one measurement, in milliseconds. */
export type Samples = Record<string, number[]>;

export function percentile(values: readonly number[], p: number): number {
  const sorted = values.toSorted((a, b) => a - b);
  const at = Math.min(sorted.length - 1, Math.max(0, Math.ceil(p * sorted.length) - 1));
  return sorted[at] ?? Number.NaN;
}

export interface Budget {
  /** Percentile that must stay within the limit. */
  p: number;
  ms: number;
}

/**
 * Limits on the reference computer, explained in docs/architecture/performance.md. Only an
 * acceptance run there checks them; elsewhere two builds are compared with each other.
 */
export const budgets: Record<string, Budget> = {
  "start: usable": { p: 0.95, ms: 800 },
  "folder of 1,000: first screen": { p: 0.95, ms: 50 },
  "folder of 100,000: first screen": { p: 0.95, ms: 150 },
  "key to picture": { p: 0.95, ms: 20 },
  "scroll: frame interval": { p: 0.99, ms: 8.5 },
};

export interface Change {
  name: string;
  before: number;
  after: number;
  worse: boolean;
}

/**
 * Compares two builds measured in turns on one computer. A build is worse when its median is
 * more than 15% and 2 ms slower, and most of its samples are slower than the other's median,
 * so that single outliers on a busy computer do not count. It is also worse when it lacks a
 * measure that the other has: a broken timing point must not pass.
 */
export function compare(before: Samples, after: Samples): Change[] {
  return Object.keys(before)
    .filter((name) => (before[name]?.length ?? 0) > 0)
    .map((name) => {
      const old = percentile(before[name] ?? [], 0.5);
      const values = after[name] ?? [];
      const now = percentile(values, 0.5);
      const slower = values.filter((value) => value > old).length / values.length;
      return {
        name,
        before: old,
        after: now,
        worse: values.length === 0 || (now > old * 1.15 && now - old > 2 && slower >= 0.8),
      };
    });
}
