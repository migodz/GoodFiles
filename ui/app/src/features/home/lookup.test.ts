import { afterEach, beforeEach, expect, test, vi } from "vitest";
import { createLookup } from "./lookup";

beforeEach(() => void vi.useFakeTimers());
afterEach(() => void vi.useRealTimers());

const setup = () => {
  const ask = vi.fn(async (paths: readonly string[], _left: AbortSignal) =>
    paths.map((path) => path.length),
  );
  return { ask, lookup: createLookup({ ask, group: (path) => path[0] ?? "" }) };
};

test("what is wanted together is asked for together, divided by place", async () => {
  const { ask, lookup } = setup();
  for (const path of ["C1", "C22", "D1", "C1"]) lookup.want(path);
  await vi.runAllTimersAsync();
  expect(ask.mock.calls.map(([paths]) => paths)).toEqual([["C1", "C22"], ["D1"]]);
  expect(lookup.answers.getState().C22).toBe(3);
});

test("what was only scrolled past is not asked for", async () => {
  const { ask, lookup } = setup();
  lookup.want("C1");
  await vi.advanceTimersByTimeAsync(0);
  const leave = lookup.want("C2");
  lookup.want("C3");
  await vi.advanceTimersByTimeAsync(50);
  leave();
  await vi.runAllTimersAsync();
  expect(ask.mock.calls.map(([paths]) => paths)).toEqual([["C1"], ["C3"]]);
});

test("an answer is used until it is renewed, and stays meanwhile", async () => {
  const { ask, lookup } = setup();
  lookup.want("C1");
  await vi.runAllTimersAsync();
  lookup.want("C1");
  await vi.runAllTimersAsync();
  expect(ask).toHaveBeenCalledTimes(1);
  lookup.renew();
  expect(ask.mock.calls[0]?.[1].aborted).toBe(true);
  expect(lookup.answers.getState().C1).toBe(2);
  lookup.want("C1");
  await vi.runAllTimersAsync();
  expect(ask).toHaveBeenCalledTimes(2);
});

test("a failure of one place leaves the others alone", async () => {
  const lookup = createLookup<string>({
    ask: async ([path = ""]) => {
      if (path === "bad") throw new Error();
      return [path];
    },
    group: (path) => path,
    failed: () => "failed",
  });
  lookup.want("bad");
  lookup.want("good");
  await vi.runAllTimersAsync();
  expect([lookup.answers.getState().bad, lookup.answers.getState().good]).toEqual([
    "failed",
    "good",
  ]);
});
