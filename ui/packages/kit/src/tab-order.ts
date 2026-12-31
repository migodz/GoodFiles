import type { KeyboardEvent } from "react";

const SCROLLS = "[data-scroll-area]";
const STOPS = `a[href], button, input:not([type='radio']), input[type='radio']:checked, textarea, [tabindex], ${SCROLLS}`;

/** The browser gives the keyboard to one that has nothing else in it, or it could not be read. */
const isRead = (area: Element): boolean =>
  area.scrollHeight > area.clientHeight && controlsIn(area).length === 0;

const stopsIn = (element: Element): HTMLElement[] =>
  [...element.querySelectorAll<HTMLElement>(STOPS)].filter(
    (each) =>
      (each.tabIndex >= 0 || (each.matches(SCROLLS) && isRead(each))) &&
      each.checkVisibility({ visibilityProperty: true }),
  );

const controlsIn = (element: Element): HTMLElement[] =>
  stopsIn(element).filter((each) => each.tabIndex >= 0);

/** What gets the keyboard first: what asks for it, a text field, the main button, or any control. */
export function firstField(element: Element): HTMLElement | undefined {
  const stops = controlsIn(element);
  return (
    stops.find((each) => each.matches("[data-initial-focus]")) ??
    stops.find((each) => each.matches("input:is([type='text'], :not([type])), textarea")) ??
    stops.find((each) => each.matches("[type='submit']")) ??
    stops[0]
  );
}

/** Goes from the last control on to the first, instead of out of the window. */
export function keepTabInside(event: KeyboardEvent<HTMLElement>): void {
  if (event.key !== "Tab" || event.ctrlKey || event.altKey) return;
  const stops = stopsIn(event.currentTarget);
  const [first, last] = [stops[0], stops.at(-1)];
  const at = document.activeElement;
  const before = at === event.currentTarget;
  if (event.shiftKey ? at === first || before : at === last) {
    event.preventDefault();
    (event.shiftKey ? last : first)?.focus();
  }
}
