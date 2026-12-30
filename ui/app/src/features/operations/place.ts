import { useFolder } from "../folder/store";

export interface OpenedAt {
  x: number;
  y: number;
  byKey: boolean;
}

export const ROW_LIST = "[role='grid'][data-page-focus]";

/** Where a menu opens that no pointer has asked for. */
export function placeOfCurrent(): OpenedAt {
  const { current, selection } = useFolder.getState();
  const row = document.getElementById(`folder-row-${current}`)?.getBoundingClientRect();
  const list = document.querySelector(ROW_LIST)?.getBoundingClientRect();
  if (selection.size > 0 && row) return { x: row.left + 10, y: row.bottom, byKey: true };
  return { x: (list?.left ?? 0) + 10, y: Math.max(list?.top ?? 0, 0) + 40, byKey: true };
}
