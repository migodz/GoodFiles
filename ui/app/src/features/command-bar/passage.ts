// A passage from inside a file, shortened to what fits beside the name.
import type { Excerpt } from "@goodfiles/contracts";

export interface Part {
  text: string;
  matched: boolean;
}

/** So much stands before the first match, so that it is in sight in the narrowest list. */
const BEFORE = 12;
/** The end of a word or a number just before that, which stays whole. */
const WORD = /[A-Za-z0-9.,]{1,8}\s?$/;
/** Fills the widest list. The rest would only take time to lay out. */
const LENGTH = 160;

/** Not between the halves of a character. */
const whole = (text: string, at: number) =>
  /[\uDC00-\uDFFF]/.test(text[at] ?? "") && at > 0 ? at - 1 : at;

/** Line breaks become spaces, and what is cut off is marked. */
export function passageParts({ text, highlights }: Excerpt): Part[] {
  const start = highlights[0]?.start ?? 0;
  const first = start < text.length ? start : 0;
  let at = 0;
  if (first > BEFORE + 1) {
    const cut = first - BEFORE;
    at = whole(text, cut - (WORD.exec(text.slice(Math.max(0, cut - 9), cut))?.[0].length ?? 0));
  }
  const last = at + LENGTH < text.length ? whole(text, at + LENGTH) : text.length;
  const parts: Part[] = at > 0 ? [{ text: "…", matched: false }] : [];
  const add = (to: number, matched: boolean) => {
    if (to > at) parts.push({ text: text.slice(at, to).replace(/\s/g, " "), matched });
    at = Math.max(at, to);
  };
  for (const { start, end } of highlights) {
    if (start >= last) break;
    // One inside another is marked already.
    if (end <= Math.max(start, at)) continue;
    add(start, false);
    add(Math.min(end, last), true);
  }
  add(last, false);
  if (last < text.length) parts.push({ text: "…", matched: false });
  return parts;
}
