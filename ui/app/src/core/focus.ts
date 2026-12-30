// Moves the keyboard between the parts of the window. A part is an element with `data-area`;
// inside it, `data-page-focus` marks what receives the keyboard, such as the list of a folder.

/** What receives the keyboard, the first match in this order. */
const TARGETS = [
  "[data-page-focus]",
  "[aria-current], [role='tab'][aria-selected='true']",
  "button:not(:disabled), input, a[href], [tabindex='0']",
];

function focusArea(area: Element): boolean {
  for (const selector of TARGETS) {
    const target = area.querySelector<HTMLElement>(selector);
    target?.focus({ preventScroll: true });
    if (target) return true;
  }
  return false;
}

/** Gives the keyboard to the page. */
export function focusPage(): void {
  const page = document.querySelector("[data-area='page']");
  if (page) focusArea(page);
}

/** Gives it to the page if the element that had it is gone after the next drawing. */
export function keepFocus(): void {
  requestAnimationFrame(() => {
    const target = document.querySelector<HTMLElement>("[data-area='page'] [data-page-focus]");
    if (document.activeElement === document.body) target?.focus({ preventScroll: true });
  });
}

/** Goes to the next visible part of the window, or back with -1. */
export function stepArea(by: number): void {
  const areas = [...document.querySelectorAll("[data-area]")].filter((area) =>
    area.checkVisibility(),
  );
  const at = areas.findIndex((area) => area.contains(document.activeElement));
  const start = at < 0 ? areas.findIndex((area) => area.matches("[data-area='page']")) : at;
  for (let i = 1; i < areas.length; i++) {
    const area = areas.at((start + by * i) % areas.length);
    if (area && focusArea(area)) return;
  }
}
