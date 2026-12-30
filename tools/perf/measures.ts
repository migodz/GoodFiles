// What the page measures while it is used. Input goes through the browser's debugging protocol
// and reaches only this page.
import type { Page } from "@playwright/test";

interface Recorder {
  times: number[];
  running: boolean;
}

/** Fails when the page is hidden or hardly draws: every other number would be wrong. */
export async function checkDrawing(page: Page): Promise<void> {
  if ((await page.evaluate(() => document.visibilityState)) !== "visible") {
    throw new Error("The page is hidden. Is the screen locked or the window minimised?");
  }
  const intervals = await frames(page, () => page.waitForTimeout(300));
  // Displays draw 60 times a second or more; a page that Windows holds back about once.
  if (intervals.length < 10) {
    throw new Error(`The page drew ${intervals.length} frames in 300 ms. Is the screen off?`);
  }
}

/** Time from each frame to the next while `action` runs. */
async function frames(page: Page, action: () => Promise<unknown>): Promise<number[]> {
  await page.evaluate(() => {
    const state: Recorder = { times: [], running: true };
    (globalThis as { perfFrames?: Recorder }).perfFrames = state;
    const next = (time: number) => {
      state.times.push(time);
      if (state.running) requestAnimationFrame(next);
    };
    requestAnimationFrame(next);
  });
  await action();
  const times = await page.evaluate(() => {
    const { perfFrames: state } = globalThis as { perfFrames?: Recorder };
    if (!state) return [];
    state.running = false;
    return state.times;
  });
  return times.slice(1).map((time, i) => time - (times[i] ?? time));
}

/** Runs `action` and says how long the main thread worked meanwhile. */
async function working<T>(page: Page, action: () => Promise<T>): Promise<[T, number]> {
  const session = await page.context().newCDPSession(page);
  try {
    await session.send("Performance.enable", { timeDomain: "threadTicks" });
    const worked = async () => {
      const { metrics } = await session.send("Performance.getMetrics");
      const metric = metrics.find(({ name }) => name === "TaskDuration");
      if (!metric) throw new Error("The browser does not tell how long the main thread worked");
      return metric.value * 1000;
    };
    const before = await worked();
    const result = await action();
    return [result, (await worked()) - before];
  } finally {
    await session.detach();
  }
}

async function workPerFrame(page: Page, action: () => Promise<unknown>) {
  const [intervals, work] = await working(page, () => frames(page, action));
  return { intervals, work: work / intervals.length };
}

/**
 * Pixels without rows in the visible part of the list while `action` runs: in every frame just
 * before it is drawn, and at every scroll event before the list hears of it. The browser itself
 * moves the picture before it sends that event, so what is missing then can have been on
 * screen. When the page sets the position (`byPage`), nothing is drawn in between, and only the
 * frames count. Apart from the other measures, because looking takes time as well.
 */
async function missingRows(
  page: Page,
  byPage: boolean,
  action: () => Promise<unknown>,
): Promise<number[]> {
  await page.evaluate((onlyFrames) => {
    const view = document.querySelector("[data-scroll-area]:has([role=grid])");
    if (!view) throw new Error("The list is not visible");
    const missing: number[] = [];
    const look = () => {
      const box = view.getBoundingClientRect();
      const list = view.querySelector("[role=row][id]")?.parentElement?.parentElement;
      const all = list?.getBoundingClientRect();
      if (!list || !all) return missing.push(box.height);
      const top = Math.max(box.top, all.top);
      const bottom = Math.min(box.bottom, all.bottom);
      let covered = 0;
      for (const row of list.children) {
        const { top: from, bottom: to } = row.getBoundingClientRect();
        covered += Math.max(0, Math.min(to, bottom) - Math.max(from, top));
      }
      // Positions have fractions.
      return missing.push(Math.max(0, Math.floor(bottom - top - covered)));
    };
    let running = true;
    // The browser sends scroll events before it calls this, and draws afterwards. A message or
    // a timer would come after drawing, when rows that were late are there already.
    const next = () => {
      if (!running) return;
      look();
      requestAnimationFrame(next);
    };
    requestAnimationFrame(next);
    if (!onlyFrames) addEventListener("scroll", look, true);
    (globalThis as { perfMissing?: () => number[] }).perfMissing = () => {
      running = false;
      removeEventListener("scroll", look, true);
      return missing;
    };
  }, byPage);
  await action();
  return page.evaluate(
    () => (globalThis as { perfMissing?: () => number[] }).perfMissing?.() ?? [],
  );
}

/**
 * Longest time from one frame to the next while the pointer rests and the list draws the rows
 * around the visible part. Uses the time at which a frame really begins: the one that
 * `requestAnimationFrame` passes on is the planned one, which hides up to two frames.
 */
const longestFrameAtRest = (page: Page): Promise<number> =>
  page.evaluate(
    () =>
      new Promise<number>((resolve, reject) => {
        const view = document.querySelector("[data-scroll-area]:has([role=grid])");
        if (!view) throw new Error("The list is not visible");
        const start = performance.now();
        let changed = start;
        let drawn = false;
        // The last step of the drag still draws at first. The rows around come after a pause.
        const changes = new MutationObserver(() => {
          const now = performance.now();
          drawn ||= now - changed > 50;
          changed = now;
        });
        changes.observe(view, { attributes: true, childList: true, subtree: true });
        let last = start;
        let longest = 0;
        let after = 0;
        const next = () => {
          const now = performance.now();
          longest = Math.max(longest, now - last);
          last = now;
          if (drawn) after++;
          if (after < 4 && now - start < 1000) return requestAnimationFrame(next);
          changes.disconnect();
          if (drawn) resolve(longest);
          else reject(new Error("The list did not draw the rows around the visible part"));
        };
        requestAnimationFrame(next);
      }),
  );

/** From every press of `key` until the frame that shows its effect is finished. */
async function pressed(
  page: Page,
  key: string,
  presses: () => Promise<unknown>,
): Promise<number[]> {
  await page.getByRole("grid").focus();
  await page.evaluate((wanted) => {
    const times: number[] = [];
    const listen = (event: KeyboardEvent) => {
      if (event.key !== wanted) return;
      requestAnimationFrame(() => {
        const channel = new MessageChannel();
        channel.port1.onmessage = () => times.push(performance.now() - event.timeStamp);
        channel.port2.postMessage(null);
      });
    };
    addEventListener("keydown", listen, true);
    const stop = () => {
      removeEventListener("keydown", listen, true);
      return times;
    };
    (globalThis as { perfKeys?: () => number[] }).perfKeys = stop;
  }, key);
  await presses();
  return page.evaluate(() => (globalThis as { perfKeys?: () => number[] }).perfKeys?.() ?? []);
}

export const keys = (page: Page): Promise<number[]> =>
  pressed(page, "ArrowDown", async () => {
    for (let i = 0; i < 40; i++) {
      await page.keyboard.press("ArrowDown");
      await page.waitForTimeout(15);
    }
  });

export const selectAll = (page: Page): Promise<number[]> =>
  pressed(page, "a", async () => {
    for (let i = 0; i < 8; i++) {
      await page.keyboard.press("Control+a");
      await page.waitForTimeout(60);
      await page.keyboard.press("Escape");
      await page.waitForTimeout(60);
    }
  });

/** Three seconds of scrolling by a gesture of the browser. */
async function scrollGesture(page: Page): Promise<void> {
  const box = await page.getByRole("grid").locator("..").boundingBox();
  if (!box) throw new Error("The list is not visible");
  const session = await page.context().newCDPSession(page);
  await session.send("Input.synthesizeScrollGesture", {
    x: Math.round(box.x + box.width / 2),
    y: Math.round(box.y + box.height / 2),
    yDistance: -18_000,
    speed: 6000,
    gestureSourceType: "mouse",
  });
  await session.detach();
}

export const scroll = (page: Page) => workPerFrame(page, () => scrollGesture(page));
export const scrollMissing = (page: Page) => missingRows(page, false, () => scrollGesture(page));

/**
 * Drags the scroll bar through the whole folder and back in about two seconds. The pointer stops
 * for `rest` at five places on the way and at the end. `record` runs around the movement.
 */
async function drag<T>(
  page: Page,
  rest: (() => Promise<void>) | undefined,
  record: (action: () => Promise<void>) => Promise<T>,
): Promise<T> {
  const bar = page.locator('[data-scroll-area]:has([role="grid"]) + [aria-hidden="true"]');
  const track = await bar.boundingBox();
  const thumb = await bar.locator("> *").boundingBox();
  if (!track || !thumb) throw new Error("The scroll bar is not visible");
  const x = track.x + track.width / 2;
  const top = track.y + thumb.height / 2;
  const travel = track.height - thumb.height;
  await page.mouse.move(x, thumb.y + thumb.height / 2);
  await page.mouse.down();
  const result = await record(async () => {
    let start = performance.now();
    let rests = 0;
    for (let part = 0; part < 1; part = (performance.now() - start) / 2000) {
      await page.mouse.move(x, top + travel * (1 - Math.abs(1 - 2 * part)));
      await page.waitForTimeout(8);
      if (rest && part * 6 > rests + 1) {
        rests++;
        const stopped = performance.now();
        await rest();
        start += performance.now() - stopped;
      }
    }
    await page.mouse.move(x, top);
    await rest?.();
  });
  await page.mouse.up();
  return result;
}

export const dragScrollBar = (page: Page) =>
  drag(page, undefined, (action) => workPerFrame(page, action));

/** One value for each rest, so that hundreds of ordinary frames do not hide it. */
export async function dragWithRests(page: Page): Promise<{ longest: number[]; work: number[] }> {
  const longest: number[] = [];
  const work: number[] = [];
  const rest = async () => {
    const [frame, worked] = await working(page, () => longestFrameAtRest(page));
    longest.push(frame);
    work.push(worked);
  };
  await drag(page, rest, (action) => action());
  return { longest, work };
}

export const dragMissing = (page: Page) =>
  drag(
    page,
    () => page.waitForTimeout(150),
    (action) => missingRows(page, true, action),
  );

/** From a click on a column until the first row has changed and is drawn. */
export async function sort(page: Page): Promise<number[]> {
  const times: number[] = [];
  const column = page.getByRole("columnheader").first().getByRole("button");
  await page.getByRole("grid").focus();
  await page.keyboard.press("Home");
  // The list would follow a selected item to its new place.
  await page.keyboard.press("Escape");
  await page.locator("#folder-row-0").waitFor();
  for (let i = 0; i < 6; i++) {
    const time = page.evaluate(
      () =>
        new Promise<number>((resolve, reject) => {
          const first = () => document.querySelector("#folder-row-0")?.textContent;
          const before = first();
          const clicked = (event: MouseEvent) => {
            const start = event.timeStamp;
            const look = () => {
              const now = first();
              if (performance.now() - start > 10_000) reject(new Error("The order did not change"));
              else if (now === undefined || now === before) requestAnimationFrame(look);
              else {
                const channel = new MessageChannel();
                channel.port1.onmessage = () => resolve(performance.now() - start);
                channel.port2.postMessage(null);
              }
            };
            requestAnimationFrame(look);
          };
          addEventListener("click", clicked, { capture: true, once: true });
        }),
    );
    await column.click();
    times.push(await time);
  }
  return times;
}

/** The host measures these: `command:browse.refresh`. */
export async function refresh(page: Page): Promise<void> {
  for (let i = 0; i < 5; i++) {
    await page.keyboard.press("F5");
    await page.waitForTimeout(400);
  }
}
