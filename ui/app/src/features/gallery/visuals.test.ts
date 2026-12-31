import type { Commands } from "@goodfiles/contracts";
import { decodeFrame, Listing } from "@goodfiles/contracts";
import { encodeEntries, encodeOrder, type SampleEntry } from "@goodfiles/contracts/testing";
import { beforeEach, expect, test } from "vitest";
import { connect } from "../../core/bridge";
import { Visuals } from "./visuals";

interface Asked {
  id: number;
  method: string;
  rows: number[];
}

let asked: Asked[] = [];
let receive: (data: unknown) => void = () => undefined;
connect({
  start: (to) => {
    receive = to.message;
  },
  send({ id, method, params }) {
    const items =
      method === "media.visuals" ? (params as Commands["media.visuals"]["params"]).items : [];
    asked.push({
      id,
      method,
      rows: items.map((item) => (item.kind === "entry" ? item.entry : -1)),
    });
  },
});

const open = () => asked.filter(({ method }) => method === "media.visuals");
const settled = () => new Promise((resolve) => setTimeout(resolve));
/** Answers the oldest request that has none. */
async function answer(ok = true): Promise<void> {
  const next = asked.find(({ method }) => method === "media.visuals");
  if (!next) throw new Error("Nothing was asked");
  asked = asked.filter((each) => each !== next);
  const info = { url: "u", width: 300, height: 100, durationMs: null, approximate: false };
  receive({
    id: next.id,
    ...(ok ? { result: { items: next.rows.map(() => info) } } : { error: { code: "internal" } }),
  });
  await settled();
}

const image = (i: number, more: Partial<SampleEntry> = {}): SampleEntry => ({
  name: `${i}.jpg`,
  kind: "image",
  size: 1,
  modifiedMs: 1,
  ...more,
});

let number = 0;
function folder(entries: SampleEntry[], options: { path?: string; slow?: boolean } = {}) {
  const id = ++number;
  const listing = new Listing(id);
  const apply = (all: SampleEntry[], revision: number) => {
    listing.apply(decodeFrame(encodeEntries(id, revision, 0, all)));
    listing.apply(
      decodeFrame(encodeOrder(id, revision, all.length, Uint32Array.from(all.keys()), true)),
    );
  };
  apply(entries, 1);
  const arrived: number[][] = [];
  const visuals = new Visuals({
    listing,
    path: options.path ?? `folder ${id}`,
    slow: options.slow ?? false,
    arrived: (rows) => arrived.push([...rows]),
  });
  visuals.open();
  return { visuals, arrived, apply };
}
const images = (count: number) => Array.from({ length: count }, (_, i) => image(i));

beforeEach(() => {
  asked = [];
});

test("visible pictures are asked for first, then those around them", async () => {
  const { visuals, arrived } = folder(images(1000));
  visuals.want(500, 520, 1, 0);
  expect(open().map(({ rows }) => [rows[0], rows.length])).toEqual([
    [500, 100],
    [600, 100],
  ]);
  await answer();
  expect(arrived).toEqual([Array.from({ length: 100 }, (_, i) => 500 + i)]);
  // Used only when it disturbs nobody.
  expect(visuals.ratioOf(505)).toBeUndefined();
  visuals.use([505]);
  expect(visuals.ratioOf(505)).toBe(3);
  expect(visuals.ratioOf(506)).toBeUndefined();
  expect(visuals.answered(500, 600)).toBe(true);
  expect(visuals.answered(500, 601)).toBe(false);
});

test("in the end everything is known, except in slow places", async () => {
  const near = folder(images(1000));
  near.visuals.want(0, 20, 1, 0);
  while (open().length > 0) await answer();
  expect(near.visuals.answered(0, 1000)).toBe(true);
  const far = folder(images(1000), { slow: true });
  far.visuals.want(0, 20, 1, 0);
  while (open().length > 0) await answer();
  expect(far.visuals.answered(0, 220)).toBe(true);
  expect(far.visuals.answered(0, 1000)).toBe(false);
});

test("scrolling asks for whole batches", async () => {
  const { visuals } = folder(images(4000), { slow: true });
  let requests = 0;
  for (let row = 0; row < 1000; row += 5) {
    visuals.want(row, row + 20, 1, 0);
    while (open().length > 0) {
      requests++;
      await answer();
    }
  }
  expect(requests).toBeLessThan(20);
});

test("requests for what was passed make room", () => {
  const { visuals } = folder(images(4000), { slow: true });
  visuals.want(0, 20, 1, 0);
  visuals.want(3000, 3020, 1, 0);
  expect(asked.filter(({ method }) => method === "media.cancelPreview")).toHaveLength(2);
  expect(open().at(-2)?.rows[0]).toBe(3000);
});

test("folders have no pictures, and a failed request is not repeated", async () => {
  const { visuals } = folder([{ name: "a", kind: "folder" }, image(1), image(2)]);
  visuals.want(0, 3, 1, 1);
  expect(open().map(({ rows }) => rows)).toEqual([[1, 2]]);
  await answer(false);
  visuals.want(0, 3, 1, 1);
  expect(open()).toEqual([]);
  expect(visuals.info(1)?.url).toBeNull();
});

test("only a changed file is asked for again after a refresh", async () => {
  const { visuals, apply } = folder(images(3));
  visuals.want(0, 3, 1, 0);
  await answer();
  apply([image(0), image(1, { modifiedMs: 2 }), image(2)], 2);
  visuals.want(0, 3, 2, 0);
  expect(open().map(({ rows }) => rows)).toEqual([[1]]);
  // The old picture stays until the new one is known.
  expect(visuals.info(1)?.url).toBe("u");
});

test("an address that does not work any more is replaced", async () => {
  const { visuals } = folder(images(3));
  visuals.want(0, 3, 1, 0);
  await answer();
  visuals.again(2);
  expect(open().map(({ rows }) => rows)).toEqual([[2]]);
});

test("sizes are remembered for the way back to a folder", async () => {
  const first = folder(images(3), { path: "same" });
  first.visuals.want(0, 3, 1, 0);
  await answer();
  first.visuals.use();
  first.visuals.close();
  const second = folder(images(3), { path: "same" });
  second.visuals.recall(1);
  expect(second.visuals.placed(0, 3)).toBe(true);
  expect(second.visuals.ratioOf(2)).toBe(3);
  expect(second.visuals.info(2)).toBeUndefined();
});
