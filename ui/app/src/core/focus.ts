// Moves the keyboard between the parts of the window. A part is an element with `data-area`;
// inside it, `data-page-focus` marks what receives the keyboard, such as the list of a folder.

/** What receives the keyboard, the first match in this order. */
const TARGETS = [
  "[data-page-focus]",
  "[aria-current], [role='tab'][aria-selected='true']",
  "button:not(:disabled, [aria-disabled]), input, a[href], [tabindex='0']",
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

/** Whether a key was the last thing pressed, and not the mouse. */
let byKey = false;
export const usesKeyboard = (): boolean => byKey;
for (const type of ["keydown", "pointerdown"]) {
  addEventListener(
    type,
    () => {
      byKey = type === "keydown";
    },
    { capture: true, passive: true },
  );
}

/** Gives it to a part of the window if the element that had it is gone after the next drawing. */
export function keepFocus(part: "page" | "sidebar" = "page"): void {
  requestAnimationFrame(() => {
    if (document.activeElement !== document.body) return;
    const area = document.querySelector(`[data-area='${part}']`);
    // A page without a target is still being read, and takes the keyboard itself later.
    if (area && (part !== "page" || area.querySelector("[data-page-focus]"))) focusArea(area);
  });
}

/** Goes to the next visible part of the window, or back with -1. */
export function stepArea(by: number): void {
  // The sidebar can still be seen while it leaves.
  const areas = [...document.querySelectorAll("[data-area]")].filter(
    (area) => area.checkVisibility() && !area.closest("[inert]"),
  );
  const at = areas.findIndex((area) => area.contains(document.activeElement));
  const start = at < 0 ? areas.findIndex((area) => area.matches("[data-area='page']")) : at;
  for (let i = 1; i < areas.length; i++) {
    const area = areas.at((start + by * i) % areas.length);
    if (area && focusArea(area)) return;
  }
}
