const MINUTE = 60_000;
const STEP = 10_000;

/**
 * How long the user can still answer: a message with its count, and after how many milliseconds
 * it is another one.
 */
export function remaining(ms: number): { text: string; count: number; again: number | null } {
  if (ms >= MINUTE) {
    const count = Math.ceil(ms / MINUTE);
    // The last minute is counted in seconds, and they begin just after it has.
    const until = count > 2 ? (count - 1) * MINUTE : MINUTE - 1;
    return { text: "mcp.expiresMinutes", count, again: ms - until };
  }
  const steps = Math.max(Math.ceil(ms / STEP), 1);
  return {
    text: "mcp.expiresSeconds",
    count: (steps * STEP) / 1000,
    again: steps > 1 ? ms - (steps - 1) * STEP : null,
  };
}
