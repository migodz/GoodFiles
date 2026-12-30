/**
 * Plays the way that something comes into view, in the time and curve of its style sheet. That
 * keeps every duration in the tokens, and nothing moves for people who turned motion off.
 */
export function play(element: Element, from: Keyframe): void {
  const { transitionDuration, transitionTimingFunction } = getComputedStyle(element);
  const duration = Number.parseFloat(transitionDuration) * 1000;
  const [easing = "linear"] = /^[^(,]+(\([^)]*\))?/.exec(transitionTimingFunction) ?? [];
  if (duration > 0) element.animate([from, {}], { duration, easing });
}
