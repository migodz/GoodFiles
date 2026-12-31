// The host may still know the numbers of this page before it was loaded again.
let last = Math.floor(Date.now() / 1000);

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
