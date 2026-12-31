import { afterEach, beforeEach, expect, test, vi } from "vitest";
import { connect, type Transport } from "../../core/bridge";
import { countItems } from "./item-count";

let receive: Parameters<Transport["start"]>[0];
let measured: { id: number; measure: number; path: string }[];
let stopped: number[];
const settled = () => vi.advanceTimersByTimeAsync(0);
const answer = async (files: number) => {
  const { id } = measured.at(-1) ?? { id: 0 };
  receive.message({ id, result: { files, folders: 1 } });
  await settled();
};
const count = (path: string, left = new AbortController()) => countItems(path, left.signal);

beforeEach(() => {
  vi.useFakeTimers();
  measured = [];
  stopped = [];
  connect({
    start: (to) => {
      receive = to;
    },
    send: ({ id, method, params }) => {
      const { measure, items } = params as { measure: number; items?: { path: string }[] };
      if (method === "browse.stopMeasure") stopped.push(measure);
      else measured.push({ id, measure, path: items?.[0]?.path ?? "" });
    },
  });
});
afterEach(() => vi.useRealTimers());

test("a number that is known is counted again only after five minutes", async () => {
  const first = count("D:\\A");
  await settled();
  await answer(4);
  expect(await first).toEqual({ items: 5 });
  expect(await count("D:\\A")).toBeUndefined();
  vi.advanceTimersByTime(299_000);
  expect(await count("D:\\A")).toBeUndefined();
  expect(measured).toHaveLength(1);
  vi.advanceTimersByTime(1000);
  const again = count("D:\\A");
  await settled();
  await answer(6);
  expect(await again).toEqual({ items: 7 });
});

test("a folder that was not there is looked for each time", async () => {
  for (let i = 1; i <= 2; i++) {
    const found = count("D:\\Gone");
    await settled();
    expect(measured).toHaveLength(i);
    receive.message({ id: measured.at(-1)?.id, error: { code: "notFound" } });
    expect(await found).toBe("missing");
  }
});

test("a slow server does not hold up the disk, which counts one folder after the other", async () => {
  const left = new AbortController();
  for (const path of ["\\\\nas\\a", "\\\\nas\\b", "D:\\B", "D:\\C"]) void count(path, left);
  await settled();
  expect(measured.map(({ path }) => path)).toEqual(["\\\\nas\\a", "D:\\B"]);
  await answer(1);
  expect(measured.at(-1)?.path).toBe("D:\\C");
  // Whoever leaves the page stops what is counted, and nothing else begins.
  left.abort();
  expect(stopped).toEqual([measured[0]?.measure, measured[2]?.measure]);
  for (const { id } of [...measured]) receive.message({ id, error: { code: "cancelled" } });
  await settled();
  expect(measured).toHaveLength(3);
});
