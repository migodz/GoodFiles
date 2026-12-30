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
