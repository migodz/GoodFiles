// Work on very many items, without holding up the interface.

/** Lets the interface react and draw. */
export const pause = (): Promise<void> => new Promise((resolve) => setTimeout(resolve));

/** Once what has just changed can be seen. */
export const drawn = (): Promise<void> =>
  new Promise((resolve) => requestAnimationFrame(() => setTimeout(resolve)));

/** The interface can draw a frame after so much work. */
const SLICE_MS = 5;

/** To be called again and again: pauses whenever it is time for that. */
export function paced(): () => Promise<void> | undefined {
  let started = performance.now();
  return () => {
    if (performance.now() - started < SLICE_MS) return undefined;
    return pause().then(() => {
      started = performance.now();
    });
  };
}

/** So many can be sent to the host in no time. */
export const FEW = 1000;
