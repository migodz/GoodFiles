import { afterEach, expect, test, vi } from "vitest";
import { askUntil } from "./requests";

test("leaving before the answer cancels this request, and only this one", async () => {
  const cancel = vi.fn(async (_: number) => undefined);
  const leaving = new AbortController();
  const asked: number[] = [];
  const answers: ((answer: string) => void)[] = [];
  const ask = (request: number) => {
    asked.push(request);
    return new Promise<string>((answer) => answers.push(answer));
  };
  const first = askUntil(leaving.signal, ask, cancel);
  const second = askUntil(new AbortController().signal, ask, cancel);
  leaving.abort();
  expect(cancel.mock.calls).toEqual([[asked[0]]]);
  expect(asked[1]).toBeGreaterThan(asked[0] ?? 0);
  for (const answer of answers) answer("late");
  expect(await Promise.all([first, second])).toEqual(["late", "late"]);
});

test("after the answer or a failure there is nothing to cancel", async () => {
  const cancel = vi.fn(async (_: number) => undefined);
  const leaving = new AbortController();
  await askUntil(leaving.signal, async () => "done", cancel);
  const failed = askUntil(leaving.signal, () => Promise.reject(new Error("no")), cancel);
  await expect(failed).rejects.toThrow("no");
  leaving.abort();
  expect(cancel).not.toHaveBeenCalled();
});

afterEach(() => {
  vi.useRealTimers();
});

test("numbers go on above the old ones when the page is loaded again", async () => {
  vi.useFakeTimers({ now: new Date(2026, 11, 31), toFake: ["Date"] });
  const load = async () => {
    vi.resetModules();
    return (await import("./requests")).nextRequest;
  };
  const before = await load();
  let highest = 0;
  for (let request = 0; request < 40; request++) highest = before();
  vi.setSystemTime(Date.now() + 20_000);
  const after = (await load())();
  expect(after).toBeGreaterThan(highest);
  expect(after).toBeLessThan(2 ** 32);
});
