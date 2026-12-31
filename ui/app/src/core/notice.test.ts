import { beforeEach, expect, test } from "vitest";
import { HostError } from "./bridge";
import { closeNotice, dropNotice, notify, showError, useNotices } from "./notice";

const shown = () => useNotices.getState().notices.filter((notice) => !notice.leaving);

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

test("a request stays until it is taken away by its own id", () => {
  notify({ id: "asks", kind: "request", text: "asks" });
  for (const text of ["a", "b"]) notify({ kind: "progress", text });
  notify({ kind: "error", text: "c" });
  expect(shown().map(({ text }) => text)).toEqual(["asks", "b", "c"]);
  closeNotice();
  expect(shown().map(({ text }) => text)).toEqual(["asks"]);
  closeNotice("asks");
  expect(shown()).toEqual([]);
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
