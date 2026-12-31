/**
 * Draws the icon of the application: the mark of docs/design/icons/logo.svg on a light plate, so
 * that it stands out from light and dark taskbars alike. Every size has its own measures. Edges
 * lie on whole pixels, which is what keeps the small sizes sharp.
 */

/** Everything in pixels of the size. The mark is as wide as `sheet` and `shift` together. */
interface Measures {
  size: number;
  /** Space around the plate and its line. */
  margin: number;
  /** Radius of the corners. */
  corner: number;
  /** Width and height of each of the two sheets. */
  sheet: [width: number, height: number];
  /** How far the front sheet lies to the right of the other. */
  shift: number;
  /** Where the corners of the logo would blur: their radius, and the cut in front. */
  corners?: [radius: number, cut: number];
}

const SIZES: Measures[] = [
  { size: 16, margin: 0, corner: 4, sheet: [8, 10], shift: 2, corners: [1.5, 3] },
  { size: 20, margin: 0, corner: 4.5, sheet: [10, 12], shift: 4 },
  { size: 24, margin: 0, corner: 5.5, sheet: [11, 14], shift: 5 },
  { size: 28, margin: 1, corner: 6, sheet: [13, 16], shift: 5 },
  { size: 30, margin: 1, corner: 6.5, sheet: [14, 18], shift: 6 },
  { size: 32, margin: 1, corner: 7, sheet: [14, 18], shift: 6 },
  { size: 36, margin: 1, corner: 8, sheet: [16, 20], shift: 6 },
  { size: 40, margin: 1, corner: 9, sheet: [18, 22], shift: 8 },
  { size: 42, margin: 1, corner: 9.5, sheet: [19, 24], shift: 7 },
  { size: 48, margin: 2, corner: 10, sheet: [21, 26], shift: 9 },
  { size: 56, margin: 2, corner: 12, sheet: [26, 32], shift: 10 },
  { size: 60, margin: 2, corner: 13, sheet: [27, 34], shift: 11 },
  { size: 64, margin: 3, corner: 13, sheet: [29, 36], shift: 11 },
  { size: 72, margin: 3, corner: 15, sheet: [32, 40], shift: 12 },
  { size: 80, margin: 3, corner: 17, sheet: [36, 44], shift: 14 },
  { size: 96, margin: 4, corner: 20, sheet: [43, 52], shift: 17 },
  { size: 112, margin: 5, corner: 24, sheet: [51, 62], shift: 19 },
  { size: 128, margin: 6, corner: 27, sheet: [58, 70], shift: 22 },
  { size: 256, margin: 12, corner: 54, sheet: [115, 140], shift: 45 },
];

type Point = [x: number, y: number];
type Color = [red: number, green: number, blue: number];

/** `text-primary` and `surface-raised` of the design tokens, light. */
const INK: Color = [0x1f, 0x1d, 0x1a];
const PLATE: Color = [0xff, 0xff, 0xff];
/** Of the sheet at the back, as in the logo. */
const BACK = 0.32;
/** Of the line around the plate. It shows on a light background and disappears on a dark one. */
const EDGE = 0.2;

export interface Picture {
  size: number;
  /** Red, green, blue and opacity of each pixel, from the top left. */
  pixels: Uint8Array;
}

export function draw(): Picture[] {
  return SIZES.map((measures) => {
    const { size, margin, corner, shift, corners } = measures;
    const [width, height] = measures.sheet;
    const left = (size - width - shift) / 2;
    const top = (size - height) / 2;
    const side = size - 2 * margin;
    // Of the logo, where a sheet is 11.5 wide.
    const unit = width / 11.5;
    const line = Math.max(1, size / 128);
    const canvas = new Canvas(size);
    const inner = side - 2 * line;
    const plate = rectangle(margin + line, margin + line, inner, inner, corner - line);
    canvas.fill(rectangle(margin, margin, side, side, corner), INK, EDGE, plate);
    canvas.fill(plate, PLATE, 1);
    const radius = corners?.[0] ?? 3.2 * unit;
    const cut = corners ? straight(corners[1]) : cutOff(unit);
    const front = sheet(left + shift, top, width, height, radius, cut);
    canvas.fill(rectangle(left, top, width, height, radius), INK, BACK, front);
    canvas.fill(front, INK, 1);
    return { size, pixels: canvas.pixels() };
  });
}

/** The sheet in front, with its corner cut off. */
function sheet(x: number, y: number, width: number, height: number, radius: number, cut: Point[]) {
  const right = x + width;
  const bottom = y + height;
  return [
    ...arc([x, y + radius], [x, y], [x + radius, y]),
    ...cut.map(([left, down]): Point => [right - left, y + down]),
    ...arc([right, bottom - radius], [right, bottom], [right - radius, bottom]),
    ...arc([x + radius, bottom], [x, bottom], [x, bottom - radius]),
  ];
}

/** The cut of the logo, from the corner to the left and down. Its ends are rounded. */
function cutOff(unit: number): Point[] {
  const at = (left: number, down: number): Point => [left * unit, down * unit];
  return [
    ...curve(at(5.6, 0), at(4.75, 0), at(3.94, 0.34), at(3.34, 0.94)),
    ...curve(at(0.94, 3.34), at(0.34, 3.94), at(0, 4.75), at(0, 5.6)),
  ];
}

/** Across as many whole pixels, so that all of them are covered by half. */
const straight = (length: number): Point[] => [
  [length, 0],
  [0, length],
];

function rectangle(x: number, y: number, width: number, height: number, radius: number): Point[] {
  const right = x + width;
  const bottom = y + height;
  return [
    ...arc([x, y + radius], [x, y], [x + radius, y]),
    ...arc([right - radius, y], [right, y], [right, y + radius]),
    ...arc([right, bottom - radius], [right, bottom], [right - radius, bottom]),
    ...arc([x + radius, bottom], [x, bottom], [x, bottom - radius]),
  ];
}

/** A quarter of a circle around the inside of a corner. */
function arc(from: Point, corner: Point, to: Point): Point[] {
  const towards = (point: Point): Point => [
    point[0] + (corner[0] - point[0]) * 0.5523,
    point[1] + (corner[1] - point[1]) * 0.5523,
  ];
  return curve(from, towards(from), towards(to), to);
}

function curve(from: Point, first: Point, second: Point, to: Point): Point[] {
  return Array.from({ length: 33 }, (_, step) => {
    const t = step / 32;
    const at = (axis: 0 | 1) =>
      (1 - t) ** 3 * from[axis] +
      3 * (1 - t) ** 2 * t * first[axis] +
      3 * (1 - t) * t ** 2 * second[axis] +
      t ** 3 * to[axis];
    return [at(0), at(1)];
  });
}

/** Rows that each pixel is divided into. Along a row the covered part is exact. */
const ROWS = 32;

class Canvas {
  readonly size: number;
  /** Colours are multiplied by the opacity. */
  readonly values: Float64Array;

  constructor(size: number) {
    this.size = size;
    this.values = new Float64Array(size * size * 4);
  }

  /** Paints a shape, except for a part of it that lies within. */
  fill(shape: Point[], color: Color, opacity: number, except?: Point[]) {
    const covered = this.cover(shape);
    const left = except && this.cover(except);
    covered.forEach((part, index) => {
      const alpha = Math.max(0, part - (left?.[index] ?? 0)) * opacity;
      [...color.map((value) => value / 255), 1].forEach((value, channel) => {
        const at = index * 4 + channel;
        this.values[at] = value * alpha + (this.values[at] ?? 0) * (1 - alpha);
      });
    });
  }

  /** How much of each pixel a shape covers. */
  cover(shape: Point[]): Float64Array {
    const { size } = this;
    const covered = new Float64Array(size * size);
    for (let row = 0; row < size * ROWS; row++) {
      const y = (row + 0.5) / ROWS;
      const crossings = shape
        .flatMap(([x, top], index) => {
          const [toX, bottom] = shape.at((index + 1) % shape.length) ?? [x, top];
          return top <= y === bottom <= y ? [] : [x + ((y - top) / (bottom - top)) * (toX - x)];
        })
        .sort((a, b) => a - b);
      // The shapes have no hollows, so a row crosses their outline twice.
      const [from, to] = crossings;
      if (from === undefined || to === undefined) continue;
      const start = Math.floor(row / ROWS) * size;
      for (let x = Math.floor(from); x < Math.min(size, Math.ceil(to)); x++) {
        const part = Math.min(to, x + 1) - Math.max(from, x);
        covered[start + x] = (covered[start + x] ?? 0) + part / ROWS;
      }
    }
    return covered;
  }

  pixels(): Uint8Array {
    return Uint8Array.from(this.values, (value, index) => {
      if (index % 4 === 3) return Math.round(value * 255);
      const alpha = this.values[index - (index % 4) + 3] ?? 0;
      return alpha === 0 ? 0 : Math.round((value / alpha) * 255);
    });
  }
}
