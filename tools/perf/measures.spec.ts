// Puts known faults into the interface and checks that the measurements notice them.
import { expect, type Page, test } from "@playwright/test";
import { dragMissing, dragWithRests, scrollMissing } from "./measures.ts";

// Every measurement takes a few seconds.
test.describe.configure({ timeout: 30_000 });

const withoutRows = (missing: readonly number[]) => missing.filter((pixels) => pixels > 0).length;

async function open(page: Page) {
  await page.goto("/?page=folder&path=D:%5CWork&rows=100000");
  await page.locator('[role=grid][aria-rowcount="100000"] #folder-row-20').waitFor();
}

/** The list hears of a new position only after the picture has been drawn. */
const rowsComeLate = (page: Page) =>
  page.addInitScript(() => {
    const listen = EventTarget.prototype.addEventListener;
    EventTarget.prototype.addEventListener = function (type, listener, options) {
      const late =
        type === "scroll" && this instanceof HTMLElement && typeof listener === "function";
      const later = (event: Event) => {
        const channel = new MessageChannel();
        channel.port1.onmessage = () => (listener as (event: Event) => void)(event);
        channel.port2.postMessage(null);
      };
      listen.call(this, type, late ? later : listener, options);
    };
  });

/** Drawing the rows around the visible part takes `ms` longer. */
const restsAreSlow = (page: Page, ms: number) =>
  page.addInitScript((longer) => {
    const wait = globalThis.setTimeout;
    const slow = (run: () => void, time?: number) =>
      wait(() => {
        const start = performance.now();
        while (time === 100 && performance.now() - start < longer);
        run();
      }, time);
    globalThis.setTimeout = slow as typeof setTimeout;
  }, ms);

/** The page stops for a quarter of a second, again and again. */
const pageStops = (page: Page) =>
  page.addInitScript(() => {
    setInterval(() => {
      const start = performance.now();
      while (performance.now() - start < 250);
    }, 700);
  });

test("no rows are missing, neither with the wheel nor with the scroll bar", async ({ page }) => {
  await open(page);
  // Other tests run at the same time; when they stop the page for a moment, the wheel is ahead.
  expect(withoutRows(await scrollMissing(page))).toBeLessThanOrEqual(3);
  expect(withoutRows(await dragMissing(page))).toBe(0);
});

test("rows that come one frame late are missing", async ({ page }) => {
  await rowsComeLate(page);
  await open(page);
  expect(withoutRows(await dragMissing(page))).toBeGreaterThan(5);
});

test("rows are missing when the wheel is faster than the page", async ({ page }) => {
  await pageStops(page);
  await open(page);
  expect(withoutRows(await scrollMissing(page))).toBeGreaterThan(0);
});

test("every rest is measured on a slow computer too", async ({ page, context }) => {
  await open(page);
  const session = await context.newCDPSession(page);
  await session.send("Emulation.setCPUThrottlingRate", { rate: 4 });
  const { longest, work } = await dragWithRests(page);
  expect(longest).toHaveLength(6);
  expect(work).toHaveLength(6);
});

test("30 ms more during a rest show in the frames", async ({ page }) => {
  await restsAreSlow(page, 30);
  await open(page);
  expect(Math.min(...(await dragWithRests(page)).longest)).toBeGreaterThan(30);
});

test("contents that come later do not end a rest early", async ({ page }) => {
  await restsAreSlow(page, 30);
  await page.addInitScript(() => {
    const change = () => {
      for (const row of document.querySelectorAll("[role=row][id] *")) {
        row.toggleAttribute("data-late");
        (row as HTMLElement).style.order = String(performance.now() % 2);
      }
    };
    addEventListener("scroll", () => setTimeout(change, 20), true);
  });
  await open(page);
  expect(Math.min(...(await dragWithRests(page)).longest)).toBeGreaterThan(30);
});

test("a list that draws nothing during a rest is waited for only once", async ({ page }) => {
  await page.addInitScript(() => {
    const wait = globalThis.setTimeout;
    const never = (run: () => void, time?: number) => (time === 100 ? 0 : wait(run, time));
    globalThis.setTimeout = never as typeof setTimeout;
  });
  await open(page);
  // Six waits of five seconds would take longer than this test may.
  expect((await dragWithRests(page)).longest).toEqual([]);
});

test("slow drawing during a rest shows in the work", async ({ page, context }) => {
  await open(page);
  const usual = await dragWithRests(page);
  const other = await context.newPage();
  // Only the time that the page really has the processor counts, which is less when other tests
  // run at the same time.
  await restsAreSlow(other, 100);
  await open(other);
  const slow = await dragWithRests(other);
  const middle = (values: number[]) => values.toSorted((a, b) => a - b)[3] ?? 0;
  expect(middle(slow.work) - middle(usual.work)).toBeGreaterThan(10);
});
