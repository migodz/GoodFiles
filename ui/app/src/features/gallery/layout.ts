// Where the items of the gallery stand. Pure arithmetic: sizes and gaps are those of
// docs/design/components.md, section 9.

/** `rows`, `masonry` and `grid` are for pictures, `files` for a folder with files of any kind. */
export type Arrangement = "rows" | "masonry" | "grid" | "files";

export interface Plan {
  arrangement: Arrangement;
  width: number;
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

export const SIZES = 5;
export const DEFAULT_SIZE = 2;

/** By size. */
const MIN_WIDTH = [120, 150, 180, 240, 320];
const ROW_HEIGHT = [110, 150, 196, 250, 320];
const WELL_HEIGHT = [92, 115, 138, 184, 245];

/** The line with the name below a folder or a file, with the space above it. */
export const NAME_HEIGHT = 29;
export const FOLDER_HEIGHT = 150;

const LINE_GAP = 20;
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
  return { count, each: (width - gap * (count - 1)) / count };
}

/**
 * Divides pictures into rows that all fill the width, as near to the height as possible. Returns
 * where each row ends. After `open`, the last one may stay shorter.
 */
function breakRows(ratios: Float64Array, width: number, gap: number, height: number, open: boolean) {
  const count = ratios.length;
  const cost = new Float64Array(count + 1).fill(Number.POSITIVE_INFINITY);
  const from = new Int32Array(count + 1);
  cost[0] = 0;
  for (let end = 1; end <= count; end++) {
    let sum = 0;
    for (let start = end - 1; start >= 0; start--) {
      sum += ratios[start] ?? USUAL;
      const own = (width - gap * (end - start - 1)) / sum;
      // One that is wider than the page has to stand alone.
      if (own < height / 2 && start < end - 1) break;
      const off = own / height - 1;
      const short = open && end === count && off > 0;
      const total = (cost[start] ?? 0) + (short ? 0 : off * off);
      if (total < (cost[end] ?? 0)) {
        cost[end] = total;
        from[end] = start;
      }
    }
  }
  const ends: number[] = [];
  for (let end = count; end > 0; end = from[end] ?? 0) ends.push(end);
  return ends.reverse();
}

export class Layout {
  readonly rows: number;
  height = 0;
  readonly #x: Float64Array;
  readonly #y: Float64Array;
  readonly #width: Float64Array;
  readonly #height: Float64Array;
  readonly #columnsFrom: number;

  constructor({ arrangement, width, size, folders, rows, ratioOf }: Plan) {
    this.rows = rows;
    this.#x = new Float64Array(rows);
    this.#y = new Float64Array(rows);
    this.#width = new Float64Array(rows);
    this.#height = new Float64Array(rows);
    this.#columnsFrom = arrangement === "masonry" ? folders : rows;
    const ratio = (row: number) =>
      Math.min(Math.max(ratioOf(row) ?? USUAL, NARROWEST), WIDEST);

    if (folders > 0) {
      const columns = columnsOf(width, FOLDER_HEIGHT, 18, 4);
      this.#grid(0, folders, columns, 18, FOLDER_HEIGHT + NAME_HEIGHT, LINE_GAP);
      if (rows > folders) this.height += FOLDERS_GAP;
    }
    if (rows <= folders) return;
    const least = at(MIN_WIDTH, size);
    if (arrangement === "files") {
      const height = at(WELL_HEIGHT, size) + NAME_HEIGHT;
      this.#grid(folders, rows, columnsOf(width, least, 18), 18, height, LINE_GAP);
    } else if (arrangement === "grid") {
      const columns = columnsOf(width, least, 18);
      this.#grid(folders, rows, columns, 18, Math.round((columns.each * 2) / 3), 18);
    } else if (arrangement === "masonry") {
      this.#masonry(folders, columnsOf(width, least, 14), 14, ratio);
    } else {
      this.#rows(folders, width, at(ROW_HEIGHT, size), 10, ratio);
    }
  }

  #put(row: number, x: number, y: number, right: number, height: number): void {
    // Whole pixels, or the edges of pictures become soft.
    this.#x[row] = Math.round(x);
    this.#y[row] = y;
    this.#width[row] = Math.round(right) - Math.round(x);
    this.#height[row] = height;
  }

  #grid(
    first: number,
    end: number,
    { count, each }: ReturnType<typeof columnsOf>,
    gap: number,
    height: number,
    lineGap: number,
  ): void {
    const top = this.height;
    for (let row = first; row < end; row++) {
      const x = ((row - first) % count) * (each + gap);
      const line = Math.floor((row - first) / count);
      this.#put(row, x, top + line * (height + lineGap), x + each, height);
    }
    this.height = top + Math.ceil((end - first) / count) * (height + lineGap) - lineGap;
  }

  #masonry(
    first: number,
    { count, each }: ReturnType<typeof columnsOf>,
    gap: number,
    ratio: (row: number) => number,
  ): void {
    const free = new Float64Array(count).fill(this.height);
    for (let row = first; row < this.rows; row++) {
      let column = 0;
      for (let i = 1; i < count; i++) {
        if ((free[i] ?? 0) < (free[column] ?? 0)) column = i;
      }
      const x = column * (each + gap);
      const y = free[column] ?? 0;
      const height = Math.round(each / ratio(row));
      this.#put(row, x, y, x + each, height);
      free[column] = y + height + gap;
    }
    this.height = Math.max(...free) - gap;
  }

  #rows(
    first: number,
    width: number,
    height: number,
    gap: number,
    ratio: (row: number) => number,
  ): void {
    let y = this.height;
    for (let part = first; part < this.rows; part += PART) {
      const last = Math.min(part + PART, this.rows);
      const ratios = Float64Array.from({ length: last - part }, (_, i) => ratio(part + i));
      let start = 0;
      for (const end of breakRows(ratios, width, gap, height, last === this.rows)) {
        const sum = ratios.subarray(start, end).reduce((all, each) => all + each, 0);
        const full = (width - gap * (end - start - 1)) / sum;
        const open = last === this.rows && end === ratios.length && full > height;
        const own = open ? height : full;
        const line = Math.round(own);
        let x = 0;
        for (let i = start; i < end; i++) {
          const right = x + (ratios[i] ?? USUAL) * own;
          this.#put(part + i, x, y, right, line);
          x = right + gap;
        }
        y += line + gap;
        start = end;
      }
    }
    this.height = y - gap;
  }

  at(row: number): Box {
    return {
      x: this.#x[row] ?? 0,
      y: this.#y[row] ?? 0,
      width: this.#width[row] ?? 0,
      height: this.#height[row] ?? 0,
    };
  }

  /** The rows that can be seen between two heights. */
  between(top: number, bottom: number): number[] {
    const found: number[] = [];
    for (let row = 0; row < this.rows; row++) {
      const y = this.#y[row] ?? 0;
      if (y < bottom && y + (this.#height[row] ?? 0) > top) found.push(row);
    }
    return found;
  }

  above = (row: number): number => this.#next(row, -1);
  below = (row: number): number => this.#next(row, 1);

  /** In a column of the masonry the next one there, otherwise the nearest of the next line. */
  #next(from: number, by: 1 | -1): number {
    const { x, y, width } = this.at(from);
    const middle = x + width / 2;
    const inColumn = (row: number) => row >= this.#columnsFrom;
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
      if (off < distance) {
        nearest = row;
        distance = off;
      }
    }
    return nearest;
  }
}

export const layOut = (plan: Plan): Layout => new Layout(plan);
