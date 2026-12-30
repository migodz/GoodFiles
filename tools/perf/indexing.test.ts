import { expect, test } from "vitest";
import { type Search, whileIndexing } from "./indexing";

type State = "building" | "rebuilding" | "ready";

/** An index that is busy for `ms` after every rebuild. */
function index(ms: number, paths = ["D:\\files"]) {
  let until = 0;
  let rebuilt = 0;
  const search: Search = {
    async rebuild() {
      rebuilt++;
      until = performance.now() + ms;
    },
    async status() {
      const state: State = performance.now() < until ? "rebuilding" : "ready";
      const location = { enabled: true, state, items: 1, updatedMs: null };
      return {
        locations: paths.map((path) => ({
          ...location,
          path,
          progress: null,
          checkMinutes: null,
          partOf: null,
        })),
        excluded: [],
        pendingContents: 0,
        paused: false,
        diskBytes: 0,
      };
    },
  };
  return { search, rebuilt: () => rebuilt };
}

const wait = (ms: number) => () => new Promise<void>((resolve) => setTimeout(resolve, ms));

const absent: Search = {
  rebuild: () => Promise.reject(new Error("page.evaluate: Error: unknownCommand")),
  status: () => Promise.reject(new Error("page.evaluate: Error: unknownCommand")),
};

test("an index that is ready is built again until the measurement ends", async () => {
  const { search, rebuilt } = index(250);
  expect(await whileIndexing(search, ["D:\\files"], wait(1000))).toEqual({ works: true });
  expect(rebuilt()).toBeGreaterThanOrEqual(3);
  expect((await search.status()).locations[0]?.state).toBe("ready");
  const after = rebuilt();
  await wait(300)();
  expect(rebuilt()).toBe(after);
});

test("a build without search is measured all the same", async () => {
  let ran = false;
  const action = async () => {
    await wait(250)();
    ran = true;
  };
  expect(await whileIndexing(absent, ["D:\\files"], action)).toEqual({ works: false });
  expect(ran).toBe(true);
});

test("numbers that look good for the wrong reason are refused", async () => {
  // Nothing is indexed meanwhile.
  await expect(whileIndexing(index(0).search, ["D:\\files"], wait(500))).rejects.toThrow(/busy/);
  // The drives of the computer are indexed as well.
  const { search } = index(250, ["D:\\files", "C:\\"]);
  await expect(whileIndexing(search, ["D:\\files"], wait(10))).rejects.toThrow("C:\\");
});

test("failures of the index and of the measurement are passed on", async () => {
  const broken: Search = { ...index(250).search };
  let asked = 0;
  broken.status = async () => {
    if (asked++ > 0) throw new Error("internal");
    return index(250).search.status();
  };
  await expect(whileIndexing(broken, ["D:\\files"], wait(300))).rejects.toThrow("internal");
  const fails = () => Promise.reject(new Error("no list"));
  await expect(whileIndexing(index(250).search, ["D:\\files"], fails)).rejects.toThrow("no list");
});
