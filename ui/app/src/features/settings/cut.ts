// Fits a line with a match in it, so that the match itself can always be read.

export interface Parts {
  page: string;
  between: string;
  text: string;
  /** What matches in `text`, in order. */
  matches: readonly { start: number; end: number }[];
}

/** How much of the page name stays, and where the text begins. Its end is cut by the browser. */
export interface Cut {
  page: number;
  from: number;
}

/**
 * All matches stay when there is room for them, or else those from the first one on. First what stands around the match gives way, evenly on both sides, and then the name of the
 * page. `widthOf` measures a text.
 */
export function cutFor(parts: Parts, room: number, widthOf: (text: string) => number): Cut {
  const { page, between, text, matches } = parts;
  const whole = { page: page.length, from: 0 };
  if (widthOf(page + between + text) <= room) return whole;
  const dots = widthOf("…");
  const start = matches[0]?.start ?? 0;
  const most = room - widthOf(page + between) - 2 * dots;
  const together = matches.findLast((each) => widthOf(text.slice(start, each.end)) <= most);
  const end = (together ?? matches[0])?.end ?? 0;
  const rest = room - widthOf(page + between + text.slice(start, end));
  const after = widthOf(text.slice(end));
  // What one side does not need is there for the other one.
  const before = rest - Math.min(after, Math.max(rest / 2, dots));
  let from = 0;
  if (widthOf(text.slice(0, start)) > before) {
    from = start;
    while (from > 0 && dots + widthOf(text.slice(from - 1, start)) <= before) from--;
  }
  const needed = (from > 0 ? dots : 0) + (after > 0 ? dots : 0);
  let kept = page.length;
  if (rest < needed) {
    const least = room - widthOf(between + text.slice(start, end)) - needed - dots;
    while (kept > 1 && widthOf(page.slice(0, kept)) > least) kept--;
  }
  return { page: kept, from };
}

let context: CanvasRenderingContext2D | null = null;

/** Tells how wide a text is in the font of an element, without a layout for every try. */
export function widthIn(element: Element): (text: string) => number {
  context ??= document.createElement("canvas").getContext("2d");
  const pen = context;
  if (!pen) return () => 0;
  const { fontWeight, fontSize, fontFamily } = getComputedStyle(element);
  pen.font = `${fontWeight} ${fontSize} ${fontFamily}`;
  return (text) => pen.measureText(text).width;
}

export const cutAround = (line: HTMLElement, parts: Parts): Cut =>
  // Not all of it, because the browser rounds.
  cutFor(parts, line.clientWidth - 1, widthIn(line));
