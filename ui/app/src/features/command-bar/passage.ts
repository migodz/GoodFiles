// A passage from inside a file, shortened to what fits beside the name.
import type { Excerpt } from "@goodfiles/contracts";

export interface Part {
  text: string;
  matched: boolean;
}

/** So much stands before the first match, so that it is in sight in the narrowest list. */
const BEFORE = 12;

/** Line breaks become spaces, and what is cut off at the start is marked. */
export function passageParts({ text, highlights }: Excerpt): Part[] {
  const line = text.replace(/\s/g, " ");
  const first = highlights[0]?.start ?? 0;
  let at = first > BEFORE + 1 ? first - BEFORE : 0;
  // Not between the halves of a character.
  if (/[\uDC00-\uDFFF]/.test(line[at] ?? "")) at -= 1;
  const parts: Part[] = at > 0 ? [{ text: "…", matched: false }] : [];
  for (const { start, end } of highlights) {
    if (start > at) parts.push({ text: line.slice(at, start), matched: false });
    parts.push({ text: line.slice(Math.max(start, at), end), matched: true });
    at = end;
  }
  if (at < line.length) parts.push({ text: line.slice(at), matched: false });
  return parts;
}
