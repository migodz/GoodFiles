let last = 0;

/** For a request that can be cancelled. Every number is higher than the ones before. */
export const nextRequest = (): number => ++last;
