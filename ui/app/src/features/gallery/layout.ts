// Where the items of the gallery stand. Pure arithmetic: sizes and gaps are those of
// docs/design/components.md, section 9.

/** `rows`, `masonry` and `grid` are for pictures, `files` for a folder with files of any kind. */
export type Arrangement = "rows" | "masonry" | "grid" | "files";

export interface Plan {
  arrangement: Arrangement;
  /** Whole pixels are used, so that nothing reaches beyond the page. */
  width: number;
  /** The window is lower than 800 px. */
  low: boolean;
  /** 0 to 4. */
  size: number;
  /** This many rows at the beginning are folders, which stand before everything else. */
  folders: number;
  rows: number;
  /** Width divided by height, `undefined` until it is known. */
  ratioOf: (row: number) => number | undefined;
}

export interface Box {
  x: number;
  y: number;
  width: number;
  height: number;
}

/** By size. */
const MIN_WIDTH = [120, 150, 180, 240, 320];
const ROW_HEIGHT = [110, 150, 196, 250, 320];
const WELL_HEIGHT = [92, 115, 138, 184, 245];

export const FOLDER_HEIGHT = 150;
/** The line with the name below a file, with the space above it. */
export const NAME_HEIGHT = 29;
/** The same below a folder. */
export const folderNameHeight = (low: boolean): number => (low ? 27 : 30);

const LINE_GAP = 20;
const ROW_GAP = 10;
const FOLDERS_GAP = 22;
/** Stands in for a picture whose size is not known, or cannot be read. */
const USUAL = 1.5;
/** Longer or higher ones lose a part of the picture, not their place. */
const NARROWEST = 0.25;
const WIDEST = 6;

/**
 * The rows of pictures are divided here, so that a size that is read later moves what follows as
 * a whole, and never into another row.
 */
export const PART = 100;

const at = (values: readonly number[], size: number) => values[size] ?? 0;

/** How many fit beside each other, and the exact width of each. */
function columnsOf(width: number, least: number, gap: number, most = Number.MAX_SAFE_INTEGER) {
  const count = Math.min(Math.max(Math.floor((width + gap) / (least + gap)), 1), most);
  return { count, each: (width - gap * (count - 1)) / count, gap };
}
type Columns = ReturnType<typeof columnsOf>;

const NOWHERE: Box = { x: 0, y: 0, width: 0, height: 0 };

/** Whole pixels, or the edges of pictures become soft. */
const across = (x: number, right: number) => ({
  x: Math.round(x),
  width: Math.round(right) - Math.round(x),
});

/** Items below each other, numbered from 0. No one begins above the one before it. */
interface Placed {
  readonly height: number;
  /** Of its items. */
  readonly highest: number;
  y(i: number): number;
  at(i: number): Box;
}

/** Items of the same size. Where they stand is worked out when it is asked for. */
class Grid implements Placed {
  readonly height: number;
  readonly highest: number;
  readonly #columns: Columns;
  readonly #line: number;

  constructor(count: number, columns: Columns, item: number, lineGap: number) {
    this.#columns = columns;
    this.highest = item;
    this.#line = item + lineGap;
    this.height = Math.max(Math.ceil(count / columns.count) * this.#line - lineGap, 0);
  }

  y(i: number): number {
    return Math.floor(i / this.#columns.count) * this.#line;
  }

  at(i: number): Box {
    const { count, each, gap } = this.#columns;
    const x = (i % count) * (each + gap);
    return { ...across(x, x + each), y: this.y(i), height: this.highest };
  }
}

/**
 * Divides pictures into rows that all fill the width, as near to the height as possible. Returns
 * where each row ends. After `open`, the last one may stay shorter.
 */
function breakRows(
  ratios: Float64Array,
  width: number,
  gap: number,
  height: number,
  open: boolean,
) {
  const count = ratios.length;
  const cost = new Float64Array(count + 1).fill(Number.POSITIVE_INFINITY);
  const from = new Int32Array(count + 1);
  cost[0] = 0;
  for (let end = 1; end <= count; end++) {
    let sum = 0;
    for (let start = end - 1; start >= 0; start--) {
      sum += ratios[start] ?? USUAL;
      const own = (width - gap * (end - start - 1)) / sum;
      const off = own / height - 1;
      const short = open && end === count && off > 0;
      const low = own < height / 2 && start < end - 1;
      // Much too low only where a picture that stands alone would be much too high.
      const total = (cost[start] ?? 0) + (short ? 0 : off * off) + (low ? 1 : 0);
      if (total < (cost[end] ?? 0)) {
        cost[end] = total;
        from[end] = start;
      }
      // More of them only make it lower. Two are always compared with one that stands alone.
      if (low) break;
    }
  }
  const ends: number[] = [];
  for (let end = count; end > 0; end = from[end] ?? 0) ends.push(end);
  return ends.reverse();
}

/** The first picture from which on these ratios differ. */
function firstChange(a: Float64Array, b: Float64Array): number {
  const count = Math.min(a.length, b.length);
  for (let i = 0; i < count; i++) if (a[i] !== b[i]) return i;
  return count;
}

/** Each picture goes to the shortest column, so what follows a change moves too. */
class Masonry implements Placed {
  readonly height: number;
  readonly highest: number;
  readonly #columns: Columns;
  readonly #ratios: Float64Array;
  readonly #y: Float64Array;
  readonly #column: Uint16Array;
  /** Where the columns end above each part. */
  readonly #free: Float64Array;
  /** Highest picture up to each part. */
  readonly #highest: Float64Array;

  constructor(ratios: Float64Array, columns: Columns, before?: Masonry) {
    const { count, gap } = columns;
    const parts = Math.ceil(ratios.length / PART);
    this.#columns = columns;
    this.#ratios = ratios;
    this.#y = new Float64Array(ratios.length);
    this.#column = new Uint16Array(ratios.length);
    this.#free = new Float64Array(parts * count);
    this.#highest = new Float64Array(parts);
    const free = new Float64Array(count);
    let highest = 0;
    let first = 0;
    if (before) {
      const same = Math.floor(firstChange(ratios, before.#ratios) / PART);
      // The part that has changed, or the last one, is placed again.
      const part = Math.min(same, parts - 1, before.#highest.length - 1);
      first = part * PART;
      this.#y.set(before.#y.subarray(0, first));
      this.#column.set(before.#column.subarray(0, first));
      this.#free.set(before.#free.subarray(0, part * count));
      this.#highest.set(before.#highest.subarray(0, part));
      free.set(before.#free.subarray(part * count, (part + 1) * count));
      highest = before.#highest[part] ?? 0;
    }
    for (let i = first; i < ratios.length; i++) {
      if (i % PART === 0) {
        this.#free.set(free, (i / PART) * count);
        this.#highest[i / PART] = highest;
      }
      let column = 0;
      for (let k = 1; k < count; k++) if ((free[k] ?? 0) < (free[column] ?? 0)) column = k;
      const y = free[column] ?? 0;
      const height = this.#heightOf(i);
      this.#y[i] = y;
      this.#column[i] = column;
      free[column] = y + height + gap;
      if (height > highest) highest = height;
    }
    this.highest = highest;
    this.height = Math.max(...free) - gap;
  }

  #heightOf(i: number): number {
    return Math.round(this.#columns.each / (this.#ratios[i] ?? USUAL));
  }

  y(i: number): number {
    return this.#y[i] ?? 0;
  }

  at(i: number): Box {
    const { each, gap } = this.#columns;
    const x = (this.#column[i] ?? 0) * (each + gap);
    return { ...across(x, x + each), y: this.y(i), height: this.#heightOf(i) };
  }
}

/** `PART` pictures that were divided into rows together. */
interface Part {
  /** The last row may be shorter. */
  open: boolean;
  count: number;
  /** Four numbers for each picture: x, y from the beginning of the part, width and height. */
  boxes: Float64Array;
  /** With the gap below. */
  height: number;
  highest: number;
}

function inRows(ratios: Float64Array, open: boolean, width: number, height: number): Part {
  const count = ratios.length;
  const boxes = new Float64Array(count * 4);
  let highest = 0;
  let y = 0;
  let start = 0;
  for (const end of breakRows(ratios, width, ROW_GAP, height, open)) {
    let sum = 0;
    for (let i = start; i < end; i++) sum += ratios[i] ?? USUAL;
    const full = (width - ROW_GAP * (end - start - 1)) / sum;
    const own = open && end === count ? Math.min(height, full) : full;
    const line = Math.round(own);
    let left = 0;
    for (let i = start; i < end; i++) {
      const right = left + (ratios[i] ?? USUAL) * own;
      const x = Math.round(left);
      boxes[i * 4] = x;
      boxes[i * 4 + 1] = y;
      boxes[i * 4 + 2] = Math.round(right) - x;
      boxes[i * 4 + 3] = line;
      left = right + ROW_GAP;
    }
    highest = Math.max(highest, line);
    y += line + ROW_GAP;
    start = end;
  }
  return { open, count, boxes, height: y, highest };
}

/** Rows that fill the width. A change stays within its part, and moves the others as a whole. */
class Rows implements Placed {
  readonly height: number;
  readonly highest: number;
  readonly #ratios: Float64Array;
  readonly #parts: Part[] = [];
  /** Where each part begins. */
  readonly #tops: Float64Array;

  constructor(ratios: Float64Array, width: number, height: number, before?: Rows) {
    this.#ratios = ratios;
    const parts = Math.ceil(ratios.length / PART);
    this.#tops = new Float64Array(parts);
    let y = 0;
    let highest = 0;
    for (let i = 0; i < parts; i++) {
      const own = ratios.subarray(i * PART, (i + 1) * PART);
      const open = i === parts - 1;
      const old = before ? before.#parts[i] : undefined;
      const same =
        before &&
        old?.open === open &&
        old.count === own.length &&
        firstChange(own, before.#ratios.subarray(i * PART)) === own.length;
      const part = same ? old : inRows(own, open, width, height);
      this.#parts.push(part);
      this.#tops[i] = y;
      y += part.height;
      highest = Math.max(highest, part.highest);
    }
    this.height = y - ROW_GAP;
    this.highest = highest;
  }

  y(i: number): number {
    const part = Math.floor(i / PART);
    return (this.#tops[part] ?? 0) + (this.#parts[part]?.boxes[(i % PART) * 4 + 1] ?? 0);
  }

  at(i: number): Box {
    const boxes = this.#parts[Math.floor(i / PART)]?.boxes;
    const k = (i % PART) * 4;
    return {
      x: boxes?.[k] ?? 0,
      y: this.y(i),
      width: boxes?.[k + 2] ?? 0,
      height: boxes?.[k + 3] ?? 0,
    };
  }
}

export class Layout {
  readonly rows: number;
  readonly height: number;
  /** Of all items. */
  readonly #highest: number;
  readonly #plan: Plan;
  readonly #folders: Grid;
  readonly #items: Placed;
  /** Where the items that follow the folders begin. */
  readonly #top: number;

  /** With the layout `before`, only what has changed since is placed again. */
  constructor(plan: Plan, before?: Layout | null) {
    const { rows, folders } = plan;
    this.#plan = plan;
    this.rows = rows;
    const name = folderNameHeight(plan.low);
    const four = columnsOf(Math.floor(plan.width), FOLDER_HEIGHT, 18, 4);
    this.#folders = new Grid(folders, four, FOLDER_HEIGHT + name, LINE_GAP);
    this.#top = this.#folders.height + (folders > 0 && rows > folders ? FOLDERS_GAP : 0);
    this.#items = itemsOf(plan, before?.fits(plan) ? before.#items : undefined);
    this.height = this.#top + (rows > folders ? this.#items.height : 0);
    this.#highest = Math.max(this.#folders.highest, this.#items.highest);
  }

  /** Items that are the same as before have the same sizes in this plan. */
  fits({ width, size }: Plan): boolean {
    return this.#plan.width === width && this.#plan.size === size;
  }

  #y(row: number): number {
    const i = row - this.#plan.folders;
    return i < 0 ? this.#folders.y(row) : this.#top + this.#items.y(i);
  }

  at(row: number): Box {
    if (row < 0 || row >= this.rows) return NOWHERE;
    const i = row - this.#plan.folders;
    if (i < 0) return this.#folders.at(row);
    const box = this.#items.at(i);
    box.y += this.#top;
    return box;
  }

  /** The rows that can be seen between two heights. */
  between(top: number, bottom: number): number[] {
    const found: number[] = [];
    // No item begins above the one before it, also in the masonry: the shortest column only grows.
    for (let row = this.#firstFrom(top - this.#highest); row < this.rows; row++) {
      const { y, height } = this.at(row);
      if (y >= bottom) break;
      if (y + height > top) found.push(row);
    }
    return found;
  }

  /** First row that begins at this height or below. */
  #firstFrom(y: number): number {
    let [from, to] = [0, this.rows];
    while (from < to) {
      const middle = (from + to) >> 1;
      if (this.#y(middle) < y) from = middle + 1;
      else to = middle;
    }
    return from;
  }

  above = (row: number): number => this.#next(row, -1);
  below = (row: number): number => this.#next(row, 1);

  /** As far up or down as fits into this distance, but at least one line. */
  further(from: number, distance: number): number {
    const by = distance < 0 ? -1 : 1;
    const start = this.at(from);
    let row = from;
    for (;;) {
      const next = this.#next(row, by);
      const { y, height } = this.at(next);
      const passed = by > 0 ? y + height - start.y : start.y + start.height - y;
      if (next === row || (row !== from && passed > Math.abs(distance))) return row;
      row = next;
    }
  }

  /** In a column of the masonry the next one there, otherwise the nearest of the next line. */
  #next(from: number, by: 1 | -1): number {
    const { x, y, width } = this.at(from);
    const middle = x + width / 2;
    const { arrangement, folders } = this.#plan;
    const inColumn = (row: number) => arrangement === "masonry" && row >= folders;
    let nearest = from;
    let distance = Number.POSITIVE_INFINITY;
    let line: number | null = null;
    for (let row = from + by; row >= 0 && row < this.rows; row += by) {
      const box = this.at(row);
      if (inColumn(from) && inColumn(row)) {
        if (box.x === x) return row;
        continue;
      }
      if (box.y === y) continue;
      line ??= box.y;
      if (box.y !== line) break;
      const off = Math.abs(box.x + box.width / 2 - middle);
      // Of two that are equally near, the left one.
      if (off < distance || (off === distance && by < 0)) {
        nearest = row;
        distance = off;
      }
    }
    return nearest;
  }
}

function itemsOf(plan: Plan, before?: Placed): Placed {
  const { arrangement, size, folders, rows, ratioOf } = plan;
  const width = Math.floor(plan.width);
  const count = rows - folders;
  const least = at(MIN_WIDTH, size);
  if (arrangement === "files" || count <= 0) {
    const item = at(WELL_HEIGHT, size) + NAME_HEIGHT;
    return new Grid(count, columnsOf(width, least, 18), item, LINE_GAP);
  }
  if (arrangement === "grid") {
    const columns = columnsOf(width, least, 18);
    return new Grid(count, columns, Math.round((columns.each * 2) / 3), 18);
  }
  const ratios = new Float64Array(count);
  for (let i = 0; i < count; i++) {
    ratios[i] = Math.min(Math.max(ratioOf(folders + i) ?? USUAL, NARROWEST), WIDEST);
  }
  if (arrangement === "masonry") {
    const old = before instanceof Masonry ? before : undefined;
    return new Masonry(ratios, columnsOf(width, least, 14), old);
  }
  const old = before instanceof Rows ? before : undefined;
  return new Rows(ratios, width, at(ROW_HEIGHT, size), old);
}

export const layOut = (plan: Plan, before?: Layout | null): Layout => new Layout(plan, before);

/** Rows that are divided into lines together with this one. */
export function partOf(row: number, folders: number): { from: number; to: number } {
  if (row < folders) return { from: folders, to: folders };
  const from = folders + Math.floor((row - folders) / PART) * PART;
  return { from, to: from + PART };
}
