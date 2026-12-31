import { afterEach, expect, test, vi } from "vitest";
import { partsOf, readLicenses } from "./license-list";

afterEach(() => vi.unstubAllGlobals());

test("the rows are divided after each opened one", () => {
  expect(partsOf(10, new Set())).toEqual([{ key: "", first: 0, count: 10, opened: false }]);
  expect(partsOf(10, new Set([6, 2]))).toEqual([
    { key: "", first: 0, count: 3, opened: true },
    { key: "2", first: 3, count: 4, opened: true },
    { key: "2,6", first: 7, count: 3, opened: false },
  ]);
  // Nothing follows the last row.
  expect(partsOf(3, new Set([2]))).toEqual([{ key: "", first: 0, count: 3, opened: true }]);
});

test("the file is read once, and again after a failure", async () => {
  vi.stubGlobal("__MOCK__", false);
  const licenses = { texts: ["MIT"], items: [] };
  const fetch = vi
    .fn()
    .mockResolvedValueOnce(new Response("", { status: 404 }))
    .mockImplementation(async () => Response.json(licenses));
  vi.stubGlobal("fetch", fetch);
  await expect(readLicenses()).rejects.toThrow("404");
  expect(await readLicenses()).toEqual(licenses);
  await readLicenses();
  expect(fetch).toHaveBeenCalledTimes(2);
});
