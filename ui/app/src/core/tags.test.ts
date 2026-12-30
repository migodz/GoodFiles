import type { Tag } from "@goodfiles/contracts";
import { beforeEach, expect, test } from "vitest";
import { connect, HostError } from "./bridge";
import { changeTags, followTags, mergeTags, removeTag, useTags } from "./tags";

const tag = (id: string, color: Tag["color"] = "gray" as Tag["color"]): Tag => ({
  id,
  name: id.toUpperCase(),
  color,
  sidebar: true,
});
/** What the host has stored. */
let stored: Tag[] = [];
let written: string[][] = [];
let deleted: string[] = [];
/** Methods that fail so many times. */
let failing: Record<string, number> = {};
/** Answers wait for this. */
let gate: Promise<unknown> = Promise.resolve();

const answer = (method: string, params: { tags: Tag[]; tag: string; from: string }) => {
  if ((failing[method] ?? 0) > 0) {
    failing[method] = (failing[method] ?? 0) - 1;
    throw new HostError({ code: "diskFull" });
  }
  if (method === "library.tags") return { tags: [...stored] };
  if (method === "library.setTags") {
    stored = params.tags;
    written.push(params.tags.map(({ id }) => id));
  }
  if (method === "library.deleteTag") {
    if (!stored.some(({ id }) => id === params.tag)) throw new HostError({ code: "notFound" });
    stored = stored.filter(({ id }) => id !== params.tag);
    deleted.push(params.tag);
  }
  if (method === "library.mergeTags") stored = stored.filter(({ id }) => id !== params.from);
  return { change: "1" };
};

beforeEach(() => {
  stored = [tag("a"), tag("b"), tag("c")];
  written = [];
  deleted = [];
  failing = {};
  gate = Promise.resolve();
  useTags.setState({ tags: [], loaded: false });
  let receive: (data: unknown) => void = () => undefined;
  connect({
    start: ({ message }) => {
      receive = message;
    },
    send: async ({ id, method, params }) => {
      if (method !== "library.tags") await gate;
      try {
        receive({ id, result: answer(method, params as never) });
      } catch (error) {
        receive({ id, error: (error as HostError).info });
      }
    },
  });
});

const names = () => useTags.getState().tags.map(({ id }) => id);
const add = (id: string) => changeTags((tags) => [...tags, tag(id)]);
const paint = (id: string) =>
  changeTags((tags) =>
    tags.map((each) => (each.id === id ? tag(id, "red" as Tag["color"]) : each)),
  );

test("a new tag never replaces those that have not been read", async () => {
  failing = { "library.tags": 1 };
  followTags();
  await add("d");
  expect(stored.map(({ id }) => id)).toEqual(["a", "b", "c", "d"]);
  expect(names()).toEqual(["a", "b", "c", "d"]);
});

test("nothing is written while the tags cannot be read", async () => {
  failing = { "library.tags": 9 };
  await expect(add("d")).rejects.toThrow();
  expect(written).toEqual([]);
});

test("after a merge failed, the next change does not delete the tag", async () => {
  followTags();
  await expect.poll(names).toEqual(["a", "b", "c"]);
  let open: (value?: unknown) => void = () => undefined;
  gate = new Promise((resolve) => {
    open = resolve;
  });
  failing = { "library.mergeTags": 1 };
  const merged = mergeTags("a", "b");
  const painted = paint("c");
  // Both show at once.
  expect(names()).toEqual(["b", "c"]);
  open();
  await expect(merged).rejects.toThrow();
  await painted;
  expect(stored.map(({ id }) => id)).toEqual(["a", "b", "c"]);
  expect(stored[2]?.color).toBe("red");
  expect(names()).toEqual(["a", "b", "c"]);
});

test("what another window has added stays", async () => {
  followTags();
  await expect.poll(names).toEqual(["a", "b", "c"]);
  stored = [...stored, tag("other")];
  await paint("a");
  expect(names()).toEqual(["a", "b", "c", "other"]);
});

test("a failed change does not stay on screen, even when the tags cannot be read again", async () => {
  followTags();
  await expect.poll(names).toEqual(["a", "b", "c"]);
  failing = { "library.deleteTag": 1 };
  const removed = removeTag("a");
  failing = { ...failing, "library.tags": 0 };
  await expect(removed).rejects.toThrow();
  failing = { "library.tags": 5 };
  expect(names()).toEqual(["a", "b", "c"]);
});

test("a tag is deleted by its name alone, whatever else has changed", async () => {
  followTags();
  await expect.poll(names).toEqual(["a", "b", "c"]);
  stored = [...stored, tag("other")];
  expect(await removeTag("a")).toBe("1");
  expect(names()).toEqual(["b", "c", "other"]);
  expect(written).toEqual([]);
});

test("a change to a tag that is gone writes nothing", async () => {
  followTags();
  await expect.poll(names).toEqual(["a", "b", "c"]);
  stored = stored.slice(1);
  expect(await removeTag("a")).toBeNull();
  expect(await changeTags((tags) => tags.map((each) => each))).toBeNull();
  expect(written).toEqual([]);
  expect(deleted).toEqual([]);
});
