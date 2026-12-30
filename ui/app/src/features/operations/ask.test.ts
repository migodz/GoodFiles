import { beforeEach, expect, test, vi } from "vitest";
import { ask, askNext, useAsked, waitForDialog } from "./ask";
import { moment } from "./attention";

const answer = (yes: boolean) => useAsked.getState().asking.answer(yes);
const shown = () => {
  const { draw, asking } = useAsked.getState();
  return asking.open ? draw?.(asking) : null;
};

vi.stubGlobal("document", { activeElement: null });

beforeEach(() => vi.useFakeTimers());

test("a question waits until the one before is answered", async () => {
  const first = ask(() => "first", moment());
  const second = ask(() => "second", moment());
  expect(shown()).toBe("first");
  answer(true);
  expect(await first).toBe(true);
  vi.advanceTimersByTime(1);
  expect(shown()).toBe("second");
  answer(false);
  expect(await second).toBe(false);
});

test("what a dialog held is gone soon after it closed", () => {
  void ask(() => "password", moment());
  answer(true);
  vi.advanceTimersByTime(1000);
  expect(useAsked.getState().draw).toBeNull();
});

test("a question waits for other dialogs as well", () => {
  let open = true;
  waitForDialog(() => open);
  void ask(() => "later", moment());
  expect(shown()).toBeNull();
  open = false;
  askNext();
  expect(shown()).toBe("later");
  answer(false);
});

test("whoever has gone on while a question waited is not asked any more", async () => {
  const field = { matches: () => true, closest: () => null } as unknown as Element;
  const before = moment();
  const first = ask(() => "first", before);
  const second = ask(() => "second", before);
  vi.stubGlobal("document", { activeElement: field });
  // It is not even put in the queue.
  expect(await ask(() => "late", before)).toBeNull();
  const third = ask(() => "third", moment());
  answer(true);
  expect(await first).toBe(true);
  vi.advanceTimersByTime(1);
  expect(await second).toBeNull();
  // The next one does not wait for it.
  expect(shown()).toBe("third");
  answer(false);
  expect(await third).toBe(false);
});
