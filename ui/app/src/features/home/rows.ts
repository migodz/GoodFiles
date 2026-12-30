// Where the arrow keys go on a page that is made of rows with different numbers of items.

interface Cell {
  key: string;
  /** Middle of the item, from 0 at the left edge of the page to 1 at the right one. */
  at: number;
}

export interface Row {
  /** Rows of the same part of the page. */
  part: string;
  cells: readonly Cell[];
}

/** Divides items into rows of so many columns. */
export function rowsOf(part: string, keys: readonly string[], columns: number): Row[] {
  const count = Math.max(columns, 1);
  return Array.from({ length: Math.ceil(keys.length / count) }, (_, row) => ({
    part,
    cells: keys
      .slice(row * count, (row + 1) * count)
      .map((key, column) => ({ key, at: (column + 0.5) / count })),
  }));
}

/** As many as fit side by side with this width at least and this gap. */
export const columnsIn = (width: number, least: number, gap: number, most: number): number =>
  Math.min(Math.max(Math.floor((width + gap) / (least + gap)), 1), most);

export function place(rows: readonly Row[], key: string | null) {
  for (const [row, { cells }] of rows.entries()) {
    const column = cells.findIndex((cell) => cell.key === key);
    if (column >= 0) return { row, column };
  }
  return null;
}

/** The item that a key leads to, or `null` when there is none in that direction. */
export function neighbour(rows: readonly Row[], key: string, pressed: string): string | null {
  if (pressed === "Home") return rows[0]?.cells[0]?.key ?? null;
  if (pressed === "End") return rows.at(-1)?.cells.at(-1)?.key ?? null;
  const from = place(rows, key);
  if (!from) return null;
  const cells = rows[from.row]?.cells ?? [];
  if (pressed === "ArrowLeft") return cells[from.column - 1]?.key ?? null;
  if (pressed === "ArrowRight") return cells[from.column + 1]?.key ?? null;
  const next = rows[from.row + (pressed === "ArrowUp" ? -1 : 1)]?.cells ?? [];
  const at = cells[from.column]?.at ?? 0;
  const [nearest] = next.toSorted((a, b) => Math.abs(a.at - at) - Math.abs(b.at - at));
  return nearest?.key ?? null;
}

/** What takes the place of an item that is gone: the one after it, or else the one before. */
export function successor(
  before: readonly Row[],
  after: readonly Row[],
  key: string,
): string | null {
  const from = place(before, key);
  const part = from && before[from.row]?.part;
  const keysIn = (rows: readonly Row[]) =>
    rows.filter((row) => row.part === part).flatMap(({ cells }) => cells.map((cell) => cell.key));
  const old = keysIn(before);
  const left = new Set(keysIn(after));
  const at = old.indexOf(key);
  return (
    old.slice(at + 1).find((each) => left.has(each)) ??
    old.slice(0, Math.max(at, 0)).findLast((each) => left.has(each)) ??
    null
  );
}
