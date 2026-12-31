import { expect, test } from "vitest";
import { type Arrangement, type Layout, layOut, type Plan } from "./layout";

const RATIOS = [1.5, 0.75, 1.6, 1.5, 1.78, 1.4, 1, 0.72];

const plan = (arrangement: Arrangement, more: Partial<Plan> = {}): Plan => ({
  arrangement,
  width: 1100,
  size: 2,
  folders: 0,
  rows: 24,
  ratioOf: (row) => RATIOS[row % RATIOS.length] ?? 1.5,
  ...more,
});

const boxes = (layout: Layout) => Array.from({ length: layout.rows }, (_, row) => layout.at(row));
/** Items beside each other, from the top. */
const lines = (layout: Layout) => {
  const found = new Map<number, ReturnType<Layout["at"]>[]>();
  for (const box of boxes(layout)) found.set(box.y, [...(found.get(box.y) ?? []), box]);
  return [...found.values()];
};
const overlap = (a: ReturnType<Layout["at"]>, b: ReturnType<Layout["at"]>) =>
  a.x < b.x + b.width && b.x < a.x + a.width && a.y < b.y + b.height && b.y < a.y + a.height;

test.each(["rows", "masonry", "grid", "files"] as const)("%s: nothing overlaps", (arrangement) => {
  for (const width of [420, 733, 1100, 1688]) {
    for (const size of [0, 2, 4]) {
      const layout = layOut(plan(arrangement, { width, size, folders: 6 }));
      const all = boxes(layout);
      all.forEach((box, i) => {
        expect(box.x).toBeGreaterThanOrEqual(0);
        expect(box.x + box.width).toBeLessThanOrEqual(width);
        expect(box.y + box.height).toBeLessThanOrEqual(layout.height);
        expect(all.slice(i + 1).some((other) => overlap(box, other))).toBe(false);
      });
    }
  }
});

test("rows of pictures fill the width at about the chosen height", () => {
  const all = lines(layOut(plan("rows", { rows: 240 })));
  for (const line of all.slice(0, -1)) {
    const last = line.at(-1);
    expect((last?.x ?? 0) + (last?.width ?? 0)).toBe(1100);
    expect(line[0]?.height).toBeGreaterThan(196 * 0.7);
    expect(line[0]?.height).toBeLessThan(196 * 1.4);
  }
});

test("a last row that is not full keeps the chosen height and starts on the left", () => {
  const [first, ...others] = lines(layOut(plan("rows", { rows: 2 })));
  expect(others).toEqual([]);
  expect(first?.map(({ x, width, height }) => [x, width, height])).toEqual([
    [0, 294, 196],
    [304, 147, 196],
  ]);
});

test("a picture whose size becomes known moves only its own part of the rows", () => {
  const unknown = (row: number) => (row < 100 ? undefined : RATIOS[row % RATIOS.length]);
  const before = layOut(plan("rows", { rows: 400, ratioOf: unknown }));
  const after = layOut(plan("rows", { rows: 400 }));
  const moved = after.at(100).y - before.at(100).y;
  for (let row = 100; row < 400; row++) {
    const { x, y, width, height } = before.at(row);
    expect(after.at(row)).toEqual({ x, y: y + moved, width, height });
  }
});

test("what is taken over from the layout before is right", () => {
  const known = (count: number) =>
    plan("rows", {
      rows: 450,
      ratioOf: (row) => (row < count ? RATIOS[row % RATIOS.length] : undefined),
    });
  let before = layOut(known(0));
  for (const next of [known(130), known(450), { ...known(450), rows: 330 }, known(20)]) {
    before = layOut(next, before);
    expect(boxes(before)).toEqual(boxes(layOut(next)));
  }
  const wider = { ...known(20), width: 900 };
  expect(boxes(layOut(wider, before))).toEqual(boxes(layOut(wider)));
});

test("sizes follow the design", () => {
  expect(layOut(plan("masonry")).at(0)).toEqual({ x: 0, y: 0, width: 209, height: 139 });
  expect(layOut(plan("grid")).at(1)).toMatchObject({ x: 224, width: 205, height: 137 });
  expect(layOut(plan("files")).at(5)).toMatchObject({ x: 0, y: 187, height: 167 });
  const narrow = layOut(plan("files", { width: 996, folders: 4 }));
  expect(narrow.at(3)).toMatchObject({ x: 761, width: 235 });
  expect(lines(narrow)[1]).toHaveLength(5);
});

test("each picture of the masonry goes to the shortest column, the left one of equals", () => {
  const layout = layOut(plan("masonry"));
  const ends = new Map<number, number>();
  for (const box of boxes(layout)) {
    const free = [0, 223, 446, 668, 891].map((x) => ends.get(x) ?? 0);
    expect(box.y).toBe(Math.min(...free));
    expect([0, 223, 446, 668, 891].indexOf(box.x)).toBe(free.indexOf(box.y));
    ends.set(box.x, box.y + box.height + 14);
  }
});

test("only what is in sight is found", () => {
  for (const arrangement of ["rows", "masonry", "grid", "files"] as const) {
    const layout = layOut(plan(arrangement, { rows: 500, folders: 6 }));
    for (const top of [-400, 0, 150, 1000, 9000]) {
      const expected = boxes(layout).flatMap((box, row) =>
        box.y < top + 800 && box.y + box.height > top ? [row] : [],
      );
      expect(layout.between(top, top + 800)).toEqual(expected);
    }
  }
});

test("up and down lead to the nearest item of the next line", () => {
  const rows = layOut(plan("rows"));
  for (let row = 0; row < rows.rows; row++) {
    const down = rows.below(row);
    if (down === row) continue;
    expect(rows.at(down).y).toBeGreaterThan(rows.at(row).y);
    const middle = (at: number) => rows.at(at).x + rows.at(at).width / 2;
    const beside = boxes(rows).flatMap((box, i) => (box.y === rows.at(down).y ? [i] : []));
    const nearest = Math.min(...beside.map((i) => Math.abs(middle(i) - middle(row))));
    expect(Math.abs(middle(down) - middle(row))).toBe(nearest);
  }
});

test("up and down stay in a column of the masonry, and cross to the folders", () => {
  const layout = layOut(plan("masonry", { folders: 4 }));
  const down = layout.below(6);
  expect(layout.at(down).x).toBe(layout.at(6).x);
  expect(layout.above(down)).toBe(6);
  expect(layout.above(4)).toBe(0);
  expect(layout.below(0)).toBe(4);
  expect(layout.above(2)).toBe(2);
});
