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
export async function scroll(page: Page): Promise<number[]> {
  const box = await page.getByRole("grid").locator("..").boundingBox();
  if (!box) throw new Error("The list is not visible");
  const session = await page.context().newCDPSession(page);
  const intervals = await frames(page, () =>
    session.send("Input.synthesizeScrollGesture", {
      x: Math.round(box.x + box.width / 2),
      y: Math.round(box.y + box.height / 2),
      yDistance: -18_000,
      speed: 6000,
      gestureSourceType: "mouse",
    }),
  );
  await session.detach();
  return intervals;
}

/** Drags the scroll bar through the whole folder and back in about two seconds. */
export async function dragScrollBar(page: Page): Promise<number[]> {
  const bar = page.locator('[data-scroll-area]:has([role="grid"]) + [aria-hidden="true"]');
  const track = await bar.boundingBox();
  const thumb = await bar.locator("> *").boundingBox();
  if (!track || !thumb) throw new Error("The scroll bar is not visible");
  const x = track.x + track.width / 2;
  const top = track.y + thumb.height / 2;
  const travel = track.height - thumb.height;
  await page.mouse.move(x, thumb.y + thumb.height / 2);
  await page.mouse.down();
  const intervals = await frames(page, async () => {
    const start = performance.now();
    for (let part = 0; part < 1; part = (performance.now() - start) / 2000) {
      await page.mouse.move(x, top + travel * (1 - Math.abs(1 - 2 * part)));
      await page.waitForTimeout(8);
    }
    await page.mouse.move(x, top);
  });
  await page.mouse.up();
  return intervals;
}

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
