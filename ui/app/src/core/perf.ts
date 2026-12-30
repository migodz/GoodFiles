// Timing marks. Names and budgets are listed in docs/architecture/performance.md.
import type { PerfMark } from "@goodfiles/contracts";
import { call } from "./bridge";

let marks: PerfMark[] = [];
let scheduled = false;

/** Times count from the start of the page; the host adds the time before that. */
export function mark(name: string, durationMs?: number): void {
  const atMs = performance.now() - (durationMs ?? 0);
  marks.push(durationMs === undefined ? { name, atMs } : { name, atMs, durationMs });
  performance.mark(name);
  if (!scheduled) setTimeout(flush, 1000);
  scheduled = true;
}

/** Measures from now until the next frame has been drawn. */
export function markDrawn(name: string, since = performance.now()): void {
  requestAnimationFrame(() => {
    const channel = new MessageChannel();
    channel.port1.onmessage = () => mark(name, performance.now() - since);
    channel.port2.postMessage(null);
  });
}

function flush(): void {
  scheduled = false;
  const sent = marks;
  marks = [];
  // The browser would keep its copies for as long as the window is open.
  for (const { name } of sent) performance.clearMarks(name);
  // Timing is a diagnostic; the interface works the same without it.
  call("app.recordPerf", { marks: sent }).catch(() => undefined);
}
