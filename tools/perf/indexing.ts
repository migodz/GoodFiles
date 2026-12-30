// Keeps the search index busy while something else is measured.
import type { Page } from "@playwright/test";
import type { Commands } from "../../ui/packages/contracts/src/generated.ts";
import { request } from "../host/launch.ts";

type IndexStatus = Commands["search.indexStatus"]["result"];

export interface Search {
  rebuild(paths: string[]): Promise<unknown>;
  status(): Promise<IndexStatus>;
}

export const searchOf = (page: Page): Search => ({
  rebuild: (paths) => request(page, "search.rebuild", { paths }),
  status: () => request(page, "search.indexStatus", {}),
});

/** Says that a build has no search yet. Any other failure is one. */
const unknown = (error: unknown) => error instanceof Error && /unknownCommand/.test(error.message);

const pause = (ms: number) => new Promise((resolve) => setTimeout(resolve, ms));

const busy = ({ locations }: IndexStatus) =>
  locations.some(({ state }) => state === "building" || state === "rebuilding");

/**
 * Runs `action` while the index of `paths` is read from the start, again and again: 100,000
 * files alone take less time than a measurement. A build without search is asked just as often,
 * so that the questions themselves make no difference; `works` is false then.
 *
 * The index is ready again at the end. Fails when other places are indexed as well, or when
 * hardly anything was indexed meanwhile: the numbers would look good for the wrong reason.
 */
export async function whileIndexing(
  search: Search,
  paths: string[],
  action: () => Promise<void>,
): Promise<{ works: boolean }> {
  let works = true;
  const start = async () => {
    try {
      const { locations } = await search.status();
      const others = locations.filter(({ path, enabled }) => enabled && !paths.includes(path));
      if (others.length > 0) {
        throw new Error(`Also indexed: ${others.map(({ path }) => path).join(", ")}`);
      }
      await search.rebuild(paths);
    } catch (error) {
      if (!unknown(error)) throw error;
      works = false;
    }
  };
  await start();

  let running = true;
  let looks = 0;
  let seen = 0;
  const repeat = async () => {
    while (running) {
      const status = works ? await search.status() : await search.status().catch(() => undefined);
      looks++;
      if (status && busy(status)) seen++;
      else if (works) await search.rebuild(paths);
      await pause(100);
    }
  };
  const measured = action().finally(() => {
    running = false;
  });
  // Both end before a failure is passed on; nothing may go on in the page afterwards.
  for (const result of await Promise.allSettled([measured, repeat()])) {
    if (result.status === "rejected") throw result.reason;
  }
  if (works && seen * 2 < looks) {
    throw new Error(`The index was busy only ${seen} of ${looks} times while it was measured`);
  }
  // Otherwise the next start would go on with it, and seem slow.
  for (let i = 0; works && busy(await search.status()); i++) {
    if (i > 300) throw new Error("The index was not ready after 30 seconds");
    await pause(100);
  }
  return { works };
}
