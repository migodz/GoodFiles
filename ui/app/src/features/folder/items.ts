// What every view of a folder does in the same way: selecting and opening items with the
// mouse and the keyboard. A view reads the rows from `useFolder` and draws only those near the
// visible part. Its outermost element gets `itemKeys`, and every item `itemProps`.
import { type KeyboardEvent, type MouseEvent, type RefObject, useEffect } from "react";
import { openRow, type SelectHow, select, useFolder } from "./store";

const PREFIX = "folder-row-";

/** `id` of the element that shows a row. */
export const itemId = (row: number): string => `${PREFIX}${row}`;

export const isItem = (target: Element): boolean => target.closest(`[id^='${PREFIX}']`) !== null;

/**
 * The element with the name of an item, where a field to rename it can stand. `null` while the
 * item is not on screen or has no `FileName`.
 */
export const nameElement = (row: number): HTMLElement | null =>
  document.getElementById(itemId(row))?.querySelector<HTMLElement>("[data-file-name]") ?? null;

/** The first row that is not hidden above the visible part, also behind what stays at the top. */
export function firstVisibleRow(): number {
  const items = [...document.querySelectorAll(`[id^='${PREFIX}']`)];
  const area = items[0]?.closest("[data-scroll-area]");
  if (!items[0] || !area) return 0;
  const covered = getComputedStyle(items[0]).getPropertyValue("--covered-top");
  const top = area.getBoundingClientRect().top + (Number.parseFloat(covered) || 0);
  const rows = items
    .filter((item) => item.getBoundingClientRect().top >= top - 1)
    .map((item) => Number(item.id.slice(PREFIX.length)));
  return rows.length > 0 ? Math.min(...rows) : 0;
}

const howOf = (event: MouseEvent): SelectHow =>
  event.shiftKey ? "range" : event.ctrlKey ? "toggle" : "only";

/** For the element of one item. */
export const itemProps = (row: number, { current, selected }: ItemState) => ({
  id: itemId(row),
  "aria-selected": selected,
  "data-current": current || undefined,
  onMouseDown: (event: MouseEvent) => {
    // A press on something selected may start to drag all of it; `click` decides.
    if (event.button === 0 && (!selected || howOf(event) !== "only")) select(row, howOf(event));
  },
  onClick: (event: MouseEvent) => {
    if (selected && howOf(event) === "only") select(row);
  },
  onDoubleClick: () => openRow(row),
});

interface ItemState {
  /** The keyboard is at it. */
  current: boolean;
  selected: boolean;
}

/**
 * For the element around all items, which has the keyboard and so `tabIndex={0}`. `leadsTo` says which row a key leads
 * to from the current one; Home and End are known already. Rows beyond the ends are corrected.
 */
export const itemKeys = (leadsTo: (key: string, current: number) => number | undefined) => ({
  "data-page-focus": true,
  /** The page puts it in its place. */
  "data-items": true,
  onKeyDown: (event: KeyboardEvent) => {
    if (event.altKey || event.target !== event.currentTarget) return;
    const { key, ctrlKey, shiftKey } = event;
    const { listing, current, selection, keyboard } = useFolder.getState();
    if (key === "Enter") {
      // Only what can be seen to be chosen. A held key does not go on into the next folder.
      const id = listing?.idAt(current) ?? -1;
      if (!event.repeat && (keyboard || selection.has(id))) openRow(current);
      return;
    }
    if (key === " " && ctrlKey) {
      event.preventDefault();
      select(current, "toggle", true);
      return;
    }
    const to = key === "Home" ? 0 : key === "End" ? Number.MAX_SAFE_INTEGER : leadsTo(key, current);
    if (to === undefined) return;
    event.preventDefault();
    // The first arrow key selects the item that the keyboard is at.
    const starts = key.startsWith("Arrow") && selection.size === 0 && !ctrlKey && !shiftKey;
    select(starts ? current : to, shiftKey ? "range" : ctrlKey ? "none" : "only", true);
  },
});

/**
 * Keys work at once in a folder that was just opened, unless someone is typing or moving
 * through the sidebar with the keyboard.
 */
export function useItemFocus(items: RefObject<HTMLElement | null>): void {
  const id = useFolder(({ listing }) => listing?.id);
  // biome-ignore lint/correctness/useExhaustiveDependencies: once for every opened folder
  useEffect(() => {
    if (!document.activeElement?.matches(":focus-visible")) {
      items.current?.focus({ preventScroll: true });
    }
  }, [id]);
}
