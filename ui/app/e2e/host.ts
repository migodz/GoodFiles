import type { Commands, Events } from "@goodfiles/contracts";
import type { Page } from "@playwright/test";

/** What the interface has asked the sample host for so far, the oldest first. */
export const sentTo = <C extends keyof Commands>(
  page: Page,
  method: C,
): Promise<Commands[C]["params"][]> =>
  page.evaluate(
    (name) =>
      (globalThis as unknown as { sentToHost: { method: string; params: never }[] }).sentToHost
        .filter((sent) => sent.method === name)
        .map((sent) => sent.params),
    method,
  );

/** Lets the sample host say something by itself. */
export const hostSays = <E extends keyof Events>(
  page: Page,
  event: E,
  data: Events[E],
): Promise<void> =>
  page.evaluate(
    ([name, what]) =>
      (globalThis as unknown as { hostSays: (event: unknown, data: unknown) => void }).hostSays(
        name,
        what,
      ),
    [event, data] as const,
  );
