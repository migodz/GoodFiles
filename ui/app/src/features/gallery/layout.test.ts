import { expect, test } from "vitest";
import { type Arrangement, type Layout, layOut, PART, type Plan, partOf } from "./layout";

const RATIOS = [1.5, 0.75, 1.6, 1.5, 1.78, 1.4, 1, 0.72];

const plan = (arrangement: Arrangement, more: Partial<Plan> = {}): Plan => ({
  arrangement,
  width: 1100,
  low: false,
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
  for (const width of [420, 733, 880.6, 1100, 1688]) {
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

test.each(["rows", "masonry"] as const)("%s: what is taken over is right", (arrangement) => {
  const known = (count: number) =>
    plan(arrangement, {
      rows: 450,
      ratioOf: (row) => (row < count ? RATIOS[row % RATIOS.length] : undefined),
    });
  let before = layOut(known(0));
  for (const next of [known(130), known(450), { ...known(450), rows: 330 }, known(20)]) {
    before = layOut(next, before);
    expect(boxes(before)).toEqual(boxes(layOut(next)));
  }
  for (const other of [
    { ...known(20), width: 900 },
    { ...known(20), size: 3 },
    { ...known(20), folders: 5 },
    { ...known(20), low: true },
    { ...known(20), arrangement: arrangement === "rows" ? "masonry" : "rows" } as Plan,
  ]) {
    expect(boxes(layOut(other, before))).toEqual(boxes(layOut(other)));
  }
});

test.each(["rows", "masonry"] as const)("%s: any change gives the same as anew", (arrangement) => {
  let seed = 7;
  const random = (below: number) => {
    seed = (seed * 48271) % 2147483647;
    return seed % below;
  };
  const ratios = Array.from({ length: 700 }, () => 0.2 + random(700) / 100);
  let rows = 650;
  let before: Layout | null = null;
  for (let i = 0; i < 200; i++) {
    if (random(5) === 0)
      rows = [random(12), 5 + 100 * (1 + random(6)), 350 + random(350)][random(3)] ?? 0;
    for (let k = random(4); k > 0; k--) ratios[random(rows + 1)] = 0.2 + random(700) / 100;
    const next = plan(arrangement, { rows, folders: Math.min(rows, 5), ratioOf: (r) => ratios[r] });
    const layout: Layout = layOut(next, before);
    const anew = layOut(next);
    expect(boxes(layout)).toEqual(boxes(anew));
    expect(layout.height).toBe(anew.height);
    expect(layout.between(3000, 4000)).toEqual(anew.between(3000, 4000));
    before = layout;
  }
});

// docs/design/components.md, section 9, and screens/browse.md.
test.each([
  [0, 120, 110, 92],
  [1, 150, 150, 115],
  [2, 180, 196, 138],
  [3, 240, 250, 184],
  [4, 320, 320, 245],
])("size %i follows the design", (size, least, rowHeight, wellHeight) => {
  const first = (arrangement: Arrangement) =>
    lines(layOut(plan(arrangement, { size, rows: 40 })))[0] ?? [];
  const count = (gap: number) => Math.floor((1100 + gap) / (least + gap));
  const each = (gap: number) => (1100 - gap * (count(gap) - 1)) / count(gap);
  expect(first("masonry")).toHaveLength(count(14));
  expect(first("masonry")[1]?.x).toBe(Math.round(each(14) + 14));
  const grid = first("grid");
  expect(grid).toHaveLength(count(18));
  expect(grid[1]?.x).toBe(Math.round(each(18) + 18));
  expect(grid[0]?.height).toBe(Math.round((each(18) * 2) / 3));
  expect(lines(layOut(plan("grid", { size, rows: 40 })))[1]?.[0]?.y).toBe(
    (grid[0]?.height ?? 0) + 18,
  );
  expect(first("files")).toHaveLength(count(18));
  expect(first("files")[0]?.height).toBe(wellHeight + 29);
  expect(layOut(plan("rows", { size, rows: 1 })).at(0).height).toBe(rowHeight);
  // Three fit exactly, or just not.
  for (const [arrangement, gap] of [
    ["masonry", 14],
    ["grid", 18],
    ["files", 18],
  ] as const) {
    const beside = (width: number) => lines(layOut(plan(arrangement, { size, width })))[0]?.length;
    expect(beside(3 * least + 2 * gap)).toBe(3);
    expect(beside(3 * least + 2 * gap - 1)).toBe(2);
  }
});

test("folders stand as in the design, also in a low window", () => {
  const tops = (width: number, low: boolean) => {
    const layout = layOut(plan("files", { width, low, folders: 4 }));
    return [layout.at(3).x + layout.at(3).width, layout.at(3).height, layout.at(4).y];
  };
  expect(tops(1100, false)).toEqual([1100, 180, 412 - 210]);
  expect(tops(996, true)).toEqual([996, 177, 387 - 188]);
  expect(layOut(plan("files", { folders: 5 })).at(4)).toMatchObject({ x: 0, y: 200 });
  expect(layOut(plan("files", { folders: 24 })).height).toBe(6 * 200 - 20);
});

test("a narrow picture between wide ones does not fill the page", () => {
  for (const [width, size, ratios] of [
    [960, 4, [6, 0.25, 6]],
    [560, 2, [6, 0.46, 6]],
    [420, 2, [4, 0.75, 4]],
    [960, 4, [0.25, 6, 6]],
  ] as const) {
    const layout = layOut(
      plan("rows", { width, size, rows: 3, ratioOf: (row) => ratios[row] ?? 1 }),
    );
    for (const { height } of boxes(layout)) expect(height).toBeLessThan(320 * 1.5);
  }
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

test("wide pictures stand alone in a narrow page", () => {
  for (const [width, size, wide] of [
    [420, 2, 5],
    [500, 2, 6],
    [860, 4, 6],
  ] as const) {
    const layout = layOut(plan("rows", { width, size, rows: 6, ratioOf: () => wide }));
    expect(lines(layout).map((line) => line.length)).toEqual([1, 1, 1, 1, 1, 1]);
  }
});

test("extreme pictures have a limited size", () => {
  const [high, wide] = boxes(
    layOut(plan("masonry", { rows: 2, ratioOf: (row) => (row === 0 ? 0.01 : 100) })),
  );
  expect(high?.height).toBe(Math.round(208.8 / 0.25));
  expect(wide?.height).toBe(Math.round(208.8 / 6));
});

test("a high picture is still found after something below it has changed", () => {
  const ratios = (changed: number) => (row: number) =>
    row === 99 ? 0.25 : row === 250 ? changed : 6;
  const before = layOut(plan("masonry", { rows: 400, ratioOf: ratios(6) }));
  const after = layOut(plan("masonry", { rows: 400, ratioOf: ratios(5) }), before);
  const { y, height } = after.at(99);
  expect(after.between(y + height - 1, y + height)).toContain(99);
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

test("of two that are equally near, up and down lead to the left one", () => {
  // The second of three files stands exactly below the gap between the second and third folder.
  const layout = layOut(plan("files", { width: 1002, size: 4, folders: 4 }));
  expect(layout.above(5)).toBe(1);
  // And the second of three pictures exactly above the gap between the first and second one.
  const ratios = [1, 1, 1, 2, 2];
  const rows = layOut(plan("rows", { width: 620, rows: 5, ratioOf: (row) => ratios[row] }));
  expect(lines(rows).map((line) => line.length)).toEqual([3, 2]);
  expect(rows.below(1)).toBe(3);
});

test("a page further is as far as it fits, but at least one line", () => {
  const layout = layOut(plan("grid", { rows: 100 }));
  const { height } = layout.at(0);
  const line = height + 18;
  expect(layout.further(0, 3 * line + height)).toBe(15);
  expect(layout.further(0, 3 * line + height - 1)).toBe(10);
  expect(layout.further(52, -(3 * line + height))).toBe(37);
  expect(layout.further(0, 10)).toBe(5);
  expect(layout.further(97, 5000)).toBe(97);
  expect(layout.further(7, -5000)).toBe(2);
});

test("the pictures after the folders are divided into parts", () => {
  expect(partOf(3, 6)).toEqual({ from: 6, to: 6 });
  expect(partOf(6, 6)).toEqual({ from: 6, to: 6 + PART });
  expect(partOf(6 + PART, 6)).toEqual({ from: 6 + PART, to: 6 + 2 * PART });
});
