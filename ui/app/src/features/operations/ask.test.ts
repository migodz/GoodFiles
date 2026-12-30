import { beforeEach, expect, test, vi } from "vitest";
import { ask, askNext, useAsked, waitForDialog } from "./ask";

const answer = (yes: boolean) => useAsked.getState().asking.answer(yes);
const shown = () => {
  const { draw, asking } = useAsked.getState();
  return asking.open ? draw?.(asking) : null;
};

beforeEach(() => vi.useFakeTimers());

test("a question waits until the one before is answered", async () => {
  const first = ask(() => "first");
  const second = ask(() => "second");
  expect(shown()).toBe("first");
  answer(true);
  expect(await first).toBe(true);
  vi.advanceTimersByTime(1);
  expect(shown()).toBe("second");
  answer(false);
  expect(await second).toBe(false);
});

test("what a dialog held is gone soon after it closed", () => {
  void ask(() => "password");
  answer(true);
  vi.advanceTimersByTime(1000);
  expect(useAsked.getState().draw).toBeNull();
});

test("a question waits for other dialogs as well", () => {
  let open = true;
  waitForDialog(() => open);
  void ask(() => "later");
  expect(shown()).toBeNull();
  open = false;
  askNext();
  expect(shown()).toBe("later");
  answer(false);
});
