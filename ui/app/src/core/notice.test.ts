import { beforeEach, expect, test } from "vitest";
import { HostError } from "./bridge";
import { closeNotice, dropNotice, notify, showError, useNotices } from "./notice";

const shown = () =>
  useNotices
    .getState()
    .notices.filter((each) => !each.leaving && !("waiting" in each && each.waiting));
const texts = () => shown().map(({ text }) => text);

beforeEach(() => useNotices.setState({ notices: [] }));

test("one with the same id takes the place of the other", () => {
  notify({ id: "copy", kind: "progress", text: "copying", progress: 0.2 });
  notify({ kind: "info", text: "other" });
  notify({ id: "copy", kind: "success", text: "copied" });
  expect(shown().map(({ text }) => text)).toEqual(["copied", "other"]);
  expect(shown()[0]).not.toHaveProperty("progress");
});

test("the same action several times is counted, and the last one can be undone", () => {
  const undone: number[] = [];
  for (const count of [1, 1, 3]) {
    notify({
      kind: "success",
      text: "moved",
      values: { count, name: "Photos" },
      adds: { to: "move:Photos", many: "movedMany" },
      action: { text: "undo", run: () => void undone.push(count) },
    });
  }
  expect(shown()).toHaveLength(1);
  expect(shown()[0]).toMatchObject({ text: "movedMany", values: { count: 5, name: "Photos" } });
  void shown()[0]?.action?.run();
  expect(undone).toEqual([3]);
});

test("one that is on its way out is not counted on", () => {
  const moved = () => notify({ kind: "success", text: "moved", adds: { to: "x", many: "many" } });
  closeNotice(moved());
  moved();
  expect(shown().map(({ text }) => text)).toEqual(["moved"]);
});

test("there are never more than three, and errors stay the longest", () => {
  showError(new HostError({ code: "offline" }), "read");
  notify({ kind: "progress", text: "copying" });
  for (const text of ["a", "b", "c"]) notify({ kind: "info", text });
  expect(shown().map(({ text }) => text)).toEqual(["read", "copying", "c"]);
});

test("the same error again is not a second one", () => {
  for (let i = 0; i < 2; i += 1) showError(new HostError({ code: "offline" }));
  expect(shown()).toHaveLength(1);
  showError(new HostError({ code: "cancelled" }));
  expect(shown()).toHaveLength(1);
});

test("one that came back in time is not dropped", () => {
  const id = notify({ id: "x", kind: "info", text: "a" });
  closeNotice(id);
  notify({ id: "x", kind: "info", text: "b" });
  dropNotice(id);
  expect(shown().map(({ text }) => text)).toEqual(["b"]);
  closeNotice(id);
  dropNotice(id);
  expect(useNotices.getState().notices).toEqual([]);
});

test("work that ends like another before it does not stay on screen as work", () => {
  const adds = { to: "copy:Photos", many: "copiedMany" };
  for (const id of ["a", "b"]) notify({ id, kind: "progress", text: "copying", progress: 0.5 });
  for (const id of ["a", "b"]) {
    notify({ id, kind: "success", text: "copied", values: { count: 2 }, adds });
  }
  expect(shown()).toHaveLength(1);
  expect(shown()[0]).toMatchObject({ kind: "success", text: "copiedMany", values: { count: 4 } });
});

test("nothing takes the place of an error but the same error", () => {
  const offline = new HostError({ code: "offline" });
  for (const name of ["a.psd", "b.psd", "b.psd"]) showError(offline, "rename", { name });
  expect(shown().map(({ values }) => values?.name)).toEqual(["a.psd", "b.psd"]);
  showError(offline, "read");
  for (const kind of ["info", "success", "progress"] as const) notify({ kind, text: kind });
  expect(shown().map(({ kind }) => kind)).toEqual(["error", "error", "error"]);
});

test("an error takes the place of anything else first, and more than three wait", () => {
  notify({ kind: "error", text: "first" });
  notify({ kind: "progress", text: "copying" });
  notify({ kind: "info", text: "other" });
  notify({ kind: "error", text: "second" });
  expect(texts()).toEqual(["first", "copying", "second"]);
  const third = notify({ kind: "error", text: "third" });
  notify({ kind: "error", text: "fourth" });
  expect(texts()).toEqual(["second", "third", "fourth"]);
  closeNotice(third);
  dropNotice(third);
  expect(texts()).toEqual(["first", "second", "fourth"]);
});

test("work that was closed says only how it ended", () => {
  const copying = (progress: number) =>
    notify({ id: "copy", kind: "progress", text: "copying", progress });
  copying(0.1);
  closeNotice("copy");
  copying(0.2);
  expect(texts()).toEqual([]);
  dropNotice("copy");
  copying(0.3);
  expect(texts()).toEqual([]);
  notify({ id: "copy", kind: "error", text: "failed" });
  expect(texts()).toEqual(["failed"]);
  // It is tried again.
  copying(0);
  expect(texts()).toEqual(["copying"]);
});

test("more work than there is room for does not take turns", () => {
  const step = () =>
    ["a", "b", "c", "d"].map((id) => {
      notify({ id, kind: "progress", text: id });
      return texts();
    });
  const first = step().at(-1);
  expect(first).toHaveLength(3);
  for (const each of [...step(), ...step()]) expect(each).toEqual(first);
});
