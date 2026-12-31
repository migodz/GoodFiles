// Whether the reader still waits for what was started, or has gone on to something else. What
// ends later must not change what is selected or open a question under their hands then.

let inputs = 0;
const HOLDING = new Set(["Control", "Shift", "Alt", "Meta"]);

function count(event: Event): void {
  if (event instanceof KeyboardEvent && (event.repeat || HOLDING.has(event.key))) return;
  // An answer in a dialog belongs to what was started.
  if (event.target instanceof Element && event.target.closest("dialog")) return;
  inputs++;
}

/** Not at the window: keys that are held back while a part is read end there, see core/later. */
export function followAttention(): void {
  const options = { capture: true, passive: true };
  document.addEventListener("pointerdown", count, options);
  document.addEventListener("keydown", count, options);
}

export interface Moment {
  inputs: number;
  /** Has the keyboard. */
  focus: Element | null;
}

/** To be taken where a command starts, before it waits for anything. */
export const moment = (): Moment => ({ inputs, focus: document.activeElement });

/** Has pressed something since then, or is about to type into another field. */
export function hasGoneOn(since: Moment): boolean {
  const focus = document.activeElement;
  const isTyping = focus !== since.focus && focus?.matches("input, textarea") === true;
  return since.inputs !== inputs || (isTyping && !focus.closest("dialog"));
}
