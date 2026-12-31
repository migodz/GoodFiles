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
function folder(
  entries: SampleEntry[],
  options: { path?: string; slow?: boolean; complete?: boolean } = {},
) {
  const id = ++number;
  const listing = new Listing(id);
  const order = (count: number, rows: number[], revision: number, complete = true) =>
    listing.apply(decodeFrame(encodeOrder(id, revision, count, Uint32Array.from(rows), complete)));
  const apply = (all: SampleEntry[], revision: number, complete = true) => {
    listing.apply(decodeFrame(encodeEntries(id, revision, 0, all)));
    order(all.length, [...all.keys()], revision, complete);
  };
  apply(entries, 1, options.complete);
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

test("dragging the scroll bar slowly through a large folder asks for little", () => {
  vi.useFakeTimers();
  for (const by of [120, -120]) {
    asked = [];
    const { visuals } = folder(images(100_000));
    let row = by > 0 ? 0 : 99_000;
    // 200 times a second for three seconds.
    for (let i = 0; i < 600; i++) {
      row += by;
      visuals.want(row, row + 20, 1, 0);
      vi.advanceTimersByTime(5);
    }
    expect(open().length).toBeLessThan(10);
    vi.advanceTimersByTime(100);
    expect(open().at(-2)?.rows[0]).toBe(row);
    visuals.close();
  }
});

test("scrolling is not dragging: what comes into view is asked for at once", async () => {
  const { visuals } = folder(images(100_000));
  let time = 0;
  const clock = vi.spyOn(performance, "now").mockImplementation(() => time);
  for (let row = 0; row < 2000; row += 5) {
    visuals.want(row, row + 20, 1, 0);
    while (open().length > 0) await answer();
    expect(visuals.answered(row, row + 20)).toBe(true);
    time += 5;
  }
  clock.mockRestore();
});

test("a few changes in a folder are asked for together", async () => {
  const { visuals, apply } = folder(images(5000));
  visuals.want(0, 20, 1, 0);
  await answerAll();
  apply(
    Array.from({ length: 5000 }, (_, i) => image(i, { modifiedMs: i % 50 === 49 ? 2 : 1 })),
    2,
  );
  visuals.want(0, 20, 2, 0);
  const requests: number[] = [];
  for (let i = 0; i < 40; i++) {
    if (open().length > 0) {
      requests.push(open()[0]?.rows.length ?? 0);
      await answer();
    }
    await settled();
  }
  expect(requests).toEqual([100]);
});

test("a change that is seen is asked for at once", async () => {
  const { visuals, apply } = folder(images(5000));
  visuals.want(0, 20, 1, 0);
  await answerAll();
  apply([image(0, { modifiedMs: 2 }), ...images(5000).slice(1)], 2);
  visuals.want(0, 20, 2, 0);
  expect(open().map(({ rows }) => rows)).toEqual([[0]]);
});

test("a request that was given up is no failure", async () => {
  const { visuals } = folder(images(4000), { slow: true });
  visuals.want(0, 20, 1, 0);
  visuals.want(3000, 3020, 1, 0);
  // The host says that both were cancelled.
  await answer(false);
  await answer(false);
  await answerAll();
  await new Promise((resolve) => setTimeout(resolve, 110));
  visuals.want(0, 20, 1, 0);
  expect(open()[0]?.rows[0]).toBe(0);
});

test("an answer that comes too late does not replace a newer one", async () => {
  const { visuals, apply } = folder(images(4000), { slow: true });
  visuals.want(0, 20, 1, 0);
  const late = open()[0];
  visuals.want(3000, 3020, 1, 0);
  apply(
    Array.from({ length: 4000 }, (_, i) => image(i, { modifiedMs: 2 })),
    2,
  );
  asked = [];
  await new Promise((resolve) => setTimeout(resolve, 110));
  visuals.want(0, 20, 2, 0);
  while (open()[0]?.rows[0] !== 0) await answer();
  await answer(true, 150);
  if (late) asked = [late];
  await answer();
  visuals.use();
  expect(visuals.ratioOf(0)).toBe(1.5);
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
  const { visuals, arrived } = folder([{ name: "a", kind: "folder" }, image(1), image(2)]);
  visuals.want(0, 3, 1, 1);
  expect(open().map(({ rows }) => rows)).toEqual([[1, 2]]);
  expect(arrived).toEqual([]);
  await answer(false);
  expect(arrived).toHaveLength(1);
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

const LARGE = 8000;
/** A folder of which the pictures around row 4000 have been seen before. */
async function seenBefore(path: string): Promise<void> {
  const { visuals } = folder(images(LARGE), { path, slow: true });
  visuals.want(4000, 4020, 1, 0);
  await answerAll();
  visuals.use();
  visuals.close();
}
const knownOf = (visuals: Visuals) =>
  Array.from({ length: LARGE + 1 }, (_, row) => row).filter((row) => visuals.ratioOf(row));

test("sizes of a large folder are remembered, also after a filter for a while", async () => {
  const { visuals: first, order } = folder(images(LARGE), { path: "large", slow: true });
  first.want(4000, 4020, 1, 0);
  await answerAll();
  first.use();
  order(LARGE, [4000, 4001], 2);
  first.want(0, 2, 2, 0);
  first.use();
  first.close();
  const { visuals: second } = folder(images(LARGE), { path: "large", slow: true });
  second.recall();
  expect(knownOf(second)).toEqual(Array.from({ length: 500 }, (_, i) => 3800 + i));
});

test("numbers that belong to other files now are not used", async () => {
  await seenBefore("changed");
  const recalled = (entries: SampleEntry[]) => {
    const { visuals } = folder(entries, { path: "changed", slow: true });
    visuals.recall();
    return knownOf(visuals);
  };
  const all = images(LARGE);
  expect(recalled([image(9000), ...all])).toEqual([]);
  expect(recalled([...all, image(9000)])).toHaveLength(500);
  // One moves behind the next hundred, as after a new name.
  const moved = [...all.slice(0, 4010), ...all.slice(4011, 4130), image(4010), ...all.slice(4130)];
  expect(recalled(moved)).toEqual([
    ...Array.from({ length: 200 }, (_, i) => 3800 + i),
    ...Array.from({ length: 100 }, (_, i) => 4200 + i),
  ]);
});

test("sizes are remembered while a large folder arrives in parts", async () => {
  await seenBefore("parts");
  for (let visit = 0; visit < 2; visit++) {
    const options = { path: "parts", slow: true, complete: false };
    const { visuals, apply, order } = folder(images(1000), options);
    visuals.recall();
    visuals.want(0, 20, 1, 0);
    await answerAll();
    visuals.use();
    apply(images(LARGE), 2, false);
    // Two of those seen before are read again before the others are back.
    order(LARGE, [4010, 4011], 3, false);
    visuals.want(0, 2, 3, 0);
    await answerAll();
    visuals.use();
    apply(images(LARGE), 4);
    visuals.recall();
    expect(visuals.ratioOf(4050)).toBe(3);
    visuals.close();
  }
});

test("sizes that were read before the last part has arrived are remembered", async () => {
  const all = [...Array(LARGE).keys()];
  const { visuals, order } = folder(images(LARGE), { path: "early", slow: true });
  order(LARGE, all.slice(0, 1000), 2, false);
  visuals.want(0, 20, 2, 0);
  await answerAll();
  visuals.use();
  order(LARGE, all, 3);
  visuals.close();
  const { visuals: second } = folder(images(LARGE), { path: "early", slow: true });
  second.recall();
  expect(knownOf(second)).toHaveLength(300);
});

test("a small folder that arrives in parts gets all its sizes back", async () => {
  const first = folder(images(300), { path: "small parts" });
  first.visuals.want(0, 20, 1, 0);
  await answerAll();
  first.visuals.use();
  first.visuals.close();
  const { visuals, apply } = folder(images(50), { path: "small parts", complete: false });
  visuals.recall();
  expect(visuals.ratioOf(49)).toBe(3);
  apply(images(300), 2);
  visuals.recall();
  expect(visuals.ratioOf(299)).toBe(3);
});

test("the size of a picture that has none any more is forgotten", async () => {
  const visit = () => folder(images(3), { path: "forgotten" });
  const first = visit();
  first.visuals.want(0, 3, 1, 0);
  await answer();
  first.visuals.use();
  first.visuals.again(1);
  await answer(true, 0);
  first.visuals.use();
  expect(first.visuals.ratioOf(1)).toBeUndefined();
  first.visuals.close();
  const second = visit();
  second.visuals.recall();
  expect([0, 1, 2].map(second.visuals.ratioOf)).toEqual([3, undefined, 3]);
});

test("many sizes can be in use", async () => {
  const { visuals } = folder(images(3000));
  visuals.want(0, 20, 1, 0);
  while (open().length > 0) {
    await answer();
    visuals.use();
    await settled();
  }
  expect(Array.from({ length: 3000 }, (_, row) => visuals.ratioOf(row)).every(Boolean)).toBe(true);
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
  visuals.use([0, 1]);
  visuals.recall();
  order(count, all, 3);
  visuals.recall();
  expect(visuals.ratioOf(1)).toBe(1.5);
  // Its new size has arrived, but is not in use.
  expect(visuals.ratioOf(2)).toBe(3);
});
