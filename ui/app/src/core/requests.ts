// The host may still know the numbers from before this page was loaded again, so it goes on
// above them. That holds for up to 8 requests a second, and the numbers fit into 32 bits.
let last = Math.floor(Date.now() / 125) % 2 ** 31;

/** For a request that can be cancelled. Every number is higher than the ones before. */
export const nextRequest = (): number => ++last;

/** Asks with a new number. `cancel` gets it when `left` comes before the answer. */
export async function askUntil<T>(
  left: AbortSignal,
  ask: (request: number) => Promise<T>,
  cancel: (request: number) => Promise<unknown>,
): Promise<T> {
  const request = nextRequest();
  const leave = () => void cancel(request).catch(() => undefined);
  left.addEventListener("abort", leave);
  try {
    return await ask(request);
  } finally {
    left.removeEventListener("abort", leave);
  }
}
