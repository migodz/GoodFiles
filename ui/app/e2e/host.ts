import type { Events } from "@goodfiles/contracts";
import type { Page } from "@playwright/test";

/** What the interface has asked the host to do with this method, the first one first. */
export const sentTo = (page: Page, method: string): Promise<unknown[]> =>
  page.evaluate(
    (wanted) =>
      (globalThis as unknown as { sentToHost: { method: string; params: unknown }[] }).sentToHost
        .filter((message) => message.method === wanted)
        .map(({ params }) => params),
    method,
  );

/** The operations that were started. */
export const started = async (page: Page) =>
  ((await sentTo(page, "ops.start")) as { operation: Record<string, unknown> }[]).map(
    ({ operation }) => operation,
  );

/** Lets the host send an event, as another window or app would cause it. */
export const hostSays = <E extends keyof Events>(
  page: Page,
  event: E,
  data: Partial<Events[E]>,
): Promise<void> =>
  page.evaluate(
    ([name, value]) =>
      (globalThis as unknown as { hostSays: (event: unknown, data: unknown) => void }).hostSays(
        name,
        value,
      ),
    [event, data] as const,
  );

/**
 * Once the parts of the interface that follow after the start are there. What is pressed before
 * that is held back, see core/later.tsx, and tests press keys faster than anybody.
 */
export const allRead = async (page: Page): Promise<void> => {
  await page.waitForFunction(() => {
    const { sentToHost } = globalThis as unknown as {
      sentToHost?: { method: string; params: { marks?: { name: string }[] } }[];
    };
    const told = sentToHost?.flatMap(({ params }) => params?.marks ?? []) ?? [];
    return [...performance.getEntriesByType("mark"), ...told].some(
      ({ name }) => name === "read-ahead",
    );
  });
};
