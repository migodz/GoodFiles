import { readFileSync } from "node:fs";
import { join } from "node:path";
import { expect, test } from "vitest";
import { draw } from "./draw.ts";
import { readIcon } from "./ico.ts";

const icon = readIcon(
  readFileSync(join(import.meta.dirname, "../../crates/app/assets/goodfiles.ico")),
);

test("the icon has the sizes of small icons, the taskbar and large icons up to 300%", () => {
  // 16, 24 and 32 pixels, each at 100%, 125%, 150%, 175%, 200%, 250% and 300%.
  const scaled = [16, 24, 32].flatMap((size) =>
    [100, 125, 150, 175, 200, 250, 300].map((scaling) => (size * scaling) / 100),
  );
  // Then large icons at 350% and 400%, and those of large views. Windows scales down for others.
  const sizes = [...new Set([...scaled, 112, 128, 256])].sort((a, b) => a - b);
  expect(icon.map(({ size }) => size)).toEqual(sizes);
});

test("the icon is what the tool draws", () => {
  // After a change to the drawing, run `node tools/icon/build.ts`.
  const drawn = draw();
  for (const { size, pixels } of icon) {
    const expected = drawn.find((picture) => picture.size === size);
    expect(Buffer.from(expected?.pixels ?? []).equals(pixels), `${size} pixels`).toBe(true);
  }
});

test("the edges of the mark are sharp in every size", () => {
  for (const { size, pixels } of icon) {
    const row = (size / 2) * size;
    const colors = Array.from({ length: size }, (_, x) =>
      pixels.subarray((row + x) * 4, (row + x + 1) * 4).join(),
    );
    // The plate, the sheet at the back and the one in front. A blurred edge adds a colour.
    const opaque = colors.filter((color) => color.endsWith(",255"));
    expect(new Set(opaque).size, `${size} pixels`).toBe(3);
  }
});

test("the sheets have the proportions of the logo in every size", () => {
  // 11.5 by 14.
  for (const { size, pixels } of icon) {
    const dark = (x: number, y: number) =>
      pixels.subarray((y * size + x) * 4, (y * size + x + 1) * 4).join() === "31,29,26,255";
    const count = (at: (index: number) => boolean) =>
      Array.from({ length: size }, (_, index) => at(index)).filter(Boolean).length;
    const middle = size / 2;
    const width = count((x) => dark(x, middle));
    const height = count((y) => dark(middle, y));
    expect(width / height, `${size} pixels`).toBeGreaterThan(0.77);
    expect(width / height, `${size} pixels`).toBeLessThan(0.84);
  }
});
