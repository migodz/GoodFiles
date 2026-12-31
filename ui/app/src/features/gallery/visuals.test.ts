import type { Commands } from "@goodfiles/contracts";
import { Attribute, decodeFrame, Listing } from "@goodfiles/contracts";
import { encodeEntries, encodeOrder, type SampleEntry } from "@goodfiles/contracts/testing";
import { beforeEach, expect, test, vi } from "vitest";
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
async function answer(ok = true, width = 300): Promise<void> {
  const next = asked.find(({ method }) => method === "media.visuals");
  if (!next) throw new Error("Nothing was asked");
  asked = asked.filter((each) => each !== next);
  const info = { url: "u", width, height: 100, durationMs: null, approximate: false };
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
  const order = (count: number, rows: number[], revision: number, complete = true) =>
    listing.apply(decodeFrame(encodeOrder(id, revision, count, Uint32Array.from(rows), complete)));
  const apply = (all: SampleEntry[], revision: number) => {
    listing.apply(decodeFrame(encodeEntries(id, revision, 0, all)));
    order(all.length, [...all.keys()], revision);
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
  return { visuals, arrived, apply, order };
}
const images = (count: number) => Array.from({ length: count }, (_, i) => image(i));

/** Until nothing is missing any more. */
async function answerAll(): Promise<void> {
  do {
    while (open().length > 0) await answer();
    // Longer than the pauses between the parts.
    await settled();
    await settled();
  } while (open().length > 0);
}

beforeEach(() => {
  asked = [];
  vi.useRealTimers();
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
  await answerAll();
  expect(near.visuals.answered(0, 1000)).toBe(true);
  const far = folder(images(1000), { slow: true });
  far.visuals.want(0, 20, 1, 0);
  await answerAll();
  expect(far.visuals.answered(0, 220)).toBe(true);
  expect(far.visuals.answered(0, 1000)).toBe(false);
});

test("up to 5,000 items are read, and of more only those around", async () => {
  const all = folder(images(5000));
  all.visuals.want(0, 20, 1, 0);
  await answerAll();
  expect(all.visuals.answered(0, 5000)).toBe(true);
  const more = folder(images(5001));
  more.visuals.want(1000, 1020, 1, 0);
  await answerAll();
  expect(more.visuals.answered(800, 1220)).toBe(true);
  expect(more.visuals.answered(700, 800)).toBe(false);
  expect(more.visuals.answered(1300, 1400)).toBe(false);
});

test("many folders between the pictures do not stop the reading", async () => {
  const { visuals } = folder(
    Array.from({ length: 3000 }, (_, i) =>
      i % 1000 < 900 ? { name: `${i}`, kind: "folder" as const } : image(i),
    ),
  );
  visuals.want(0, 20, 1, 0);
  await answerAll();
  expect(visuals.info(2999)?.url).toBe("u");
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

test("after another order, what is seen comes first", () => {
  const { visuals, order } = folder(images(4000), { slow: true });
  visuals.want(0, 20, 1, 0);
  order(
    4000,
    Array.from({ length: 4000 }, (_, i) => 3999 - i),
    2,
  );
  visuals.want(0, 20, 2, 0);
  expect(asked.filter(({ method }) => method === "media.cancelPreview")).toHaveLength(2);
  expect(open().at(-2)?.rows[0]).toBe(3999);
});

test("a filter that leaves three pictures asks for these", () => {
  const { visuals, order } = folder(images(4000), { slow: true });
  visuals.want(0, 20, 1, 0);
  order(4000, [3990, 3991, 3992], 2);
  visuals.want(0, 3, 2, 0);
  expect(open().at(-1)?.rows).toEqual([3990, 3991, 3992]);
});

test("the rows are right when the order changes before the answer", async () => {
  const { visuals, arrived, order } = folder(images(250));
  visuals.want(0, 20, 1, 0);
  order(
    250,
    Array.from({ length: 250 }, (_, i) => 249 - i),
    2,
  );
  await answer();
  expect(arrived).toEqual([Array.from({ length: 100 }, (_, i) => 150 + i)]);
  order(250, [5, 0], 3);
  await answer();
  expect(arrived.at(-1)).toEqual([]);
  expect(visuals.info(5)?.url).toBe("u");
});

test("while jump follows jump, only the first and the last are asked for", async () => {
  vi.useFakeTimers();
  const { visuals } = folder(images(100_000));
  visuals.want(0, 20, 1, 0);
  asked = [];
  vi.advanceTimersByTime(1000);
  for (let row = 1000; row <= 50_000; row += 1000) {
    visuals.want(row, row + 20, 1, 0);
    vi.advanceTimersByTime(16);
  }
  expect(open().map(({ rows }) => rows[0])).toEqual([1000, 1100]);
  vi.advanceTimersByTime(100);
  expect(
    open()
      .slice(2)
      .map(({ rows }) => rows[0]),
  ).toEqual([50_000, 50_100]);
});

test("items that have not been read yet are waited for in peace", () => {
  vi.useFakeTimers();
  const { visuals, order } = folder([]);
  order(2000, [...Array(2000).keys()], 2, false);
  visuals.want(0, 20, 1, 0);
  expect(open()).toEqual([]);
  expect(vi.getTimerCount()).toBe(0);
});

test("after leaving nothing goes on", async () => {
  vi.useFakeTimers();
  const { visuals, arrived } = folder(images(4000));
  visuals.want(0, 20, 1, 0);
  visuals.want(2000, 2020, 1, 0);
  visuals.want(3000, 3020, 1, 0);
  visuals.close();
  expect(asked.filter(({ method }) => method === "media.cancelPreview")).toHaveLength(4);
  const before = open().length;
  vi.advanceTimersByTime(1000);
  vi.useRealTimers();
  while (open().length > 0) await answer();
  expect(before).toBe(4);
  expect(arrived).toEqual([]);
  expect(visuals.info(0)).toBeUndefined();
});

test("folders have no pictures, and a failed request is not repeated", async () => {
  const { visuals } = folder([{ name: "a", kind: "folder" }, image(1), image(2)]);
  visuals.want(0, 3, 1, 1);
  expect(open().map(({ rows }) => rows)).toEqual([[1, 2]]);
  await answer(false);
  visuals.want(0, 3, 1, 1);
  expect(open()).toEqual([]);
  expect(visuals.answered(0, 3)).toBe(true);
  expect(visuals.info(1)?.url).toBeNull();
  // Until the folder is read again.
  visuals.want(0, 3, 2, 1);
  expect(open().map(({ rows }) => rows)).toEqual([[1, 2]]);
  await answer();
  expect(visuals.info(1)?.url).toBe("u");
});

test("when reading again fails, the picture stays", async () => {
  const { visuals } = folder(images(3));
  visuals.want(0, 3, 1, 0);
  await answer();
  visuals.use();
  visuals.again(1);
  await answer(false);
  expect(visuals.info(1)?.url).toBe("u");
  expect(visuals.ratioOf(1)).toBe(3);
  visuals.want(0, 3, 2, 0);
  expect(open().map(({ rows }) => rows)).toEqual([[1]]);
});

test("a size that is used stays until the new one is used", async () => {
  const { visuals, apply } = folder(images(3));
  visuals.want(0, 3, 1, 0);
  await answer();
  visuals.use();
  apply([image(0), image(1, { modifiedMs: 2 }), image(2)], 2);
  visuals.want(0, 3, 2, 0);
  await answer(true, 150);
  expect(visuals.ratioOf(1)).toBe(3);
  visuals.use();
  expect(visuals.ratioOf(1)).toBe(1.5);
});

test("only a changed file is asked for again after a refresh", async () => {
  const { visuals, apply } = folder(images(3));
  visuals.want(0, 3, 1, 0);
  await answer();
  const online = image(2, { attributes: Attribute.cloudOnly });
  apply([image(0), image(1, { modifiedMs: 2 }), online], 2);
  visuals.want(0, 3, 2, 0);
  expect(open().map(({ rows }) => rows)).toEqual([[1, 2]]);
  await answer();
  // Downloaded, and another one with the same date.
  apply([image(0, { size: 2 }), image(1, { modifiedMs: 2 }), image(2)], 3);
  visuals.want(0, 3, 3, 0);
  expect(open().map(({ rows }) => rows)).toEqual([[0, 2]]);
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
  const second = folder([image(7), ...images(3)], { path: "same" });
  second.visuals.recall();
  expect(second.visuals.placed(1, 4)).toBe(true);
  expect(second.visuals.placed(0, 4)).toBe(false);
  expect(second.visuals.ratioOf(3)).toBe(3);
  expect(second.visuals.info(3)).toBeUndefined();
});

test("sizes of a large folder are remembered while its files are the same", async () => {
  const visit = (entries: SampleEntry[]) => folder(entries, { path: "large", slow: true });
  const { visuals: first, order } = visit(images(8000));
  first.want(4000, 4020, 1, 0);
  await answerAll();
  first.use();
  // A filter for a while changes nothing.
  order(8000, [4000, 4001], 2);
  first.want(0, 2, 2, 0);
  first.use();
  first.close();
  const { visuals: second } = visit(images(8000));
  second.recall();
  expect(second.ratioOf(4010)).toBe(3);
  expect(second.ratioOf(10)).toBeUndefined();
  const { visuals: third } = visit([image(9000), ...images(8000)]);
  third.recall();
  expect(third.ratioOf(4010)).toBeUndefined();
});

test.each([3, 6000])("what is known now comes before what was remembered: %i", async (count) => {
  const all = [...Array(count).keys()];
  const visit = () => folder(images(count), { path: `again ${count}`, slow: true });
  const first = visit();
  first.visuals.want(0, 3, 1, 0);
  await answer();
  first.visuals.use();
  first.visuals.close();
  asked = [];
  const { visuals, order } = visit();
  order(count, all, 2, false);
  visuals.want(0, 3, 1, 0);
  await answer(true, 150);
  visuals.use();
  visuals.recall();
  order(count, all, 3);
  visuals.recall();
  expect(visuals.ratioOf(1)).toBe(1.5);
});
