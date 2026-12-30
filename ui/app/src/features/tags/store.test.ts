import type { Tag } from "@goodfiles/contracts";
import { beforeEach, expect, test, vi } from "vitest";
import { useNotices } from "../../core/notice";
import { loadTags } from "../../core/tags";

const tag = (id: string): Tag => ({ id, name: id, color: "blue", sidebar: false });
let stored: Tag[] = [];
let before: Tag[] = [];

vi.mock("../../core/bridge", async (original) => ({
  ...(await original<object>()),
  on: () => () => undefined,
  call: async (method: string, params: { from?: string; tag?: string }) => {
    if (method === "library.tags") return { tags: stored };
    if (method === "library.revertTags") {
      stored = before;
      return {};
    }
    before = stored;
    stored = stored.filter(({ id }) => id !== (params.from ?? params.tag));
    return { change: "change" };
  },
}));
const { deleteTag, mergedInto, mergeInto } = await import("./store");

const undo = async () => {
  await useNotices.getState().notices.at(-1)?.action?.run();
  await loadTags();
};

beforeEach(async () => {
  stored = [tag("a"), tag("b"), tag("c")];
  await loadTags();
});

test("the page of a merged tag leads to the one that has its items", async () => {
  await mergeInto(tag("a"), tag("b"));
  expect(mergedInto("a")).toBe("b");
  await mergeInto(tag("b"), tag("c"));
  expect(mergedInto("a")).toBe("c");
  await deleteTag(tag("c"));
  expect(mergedInto("a")).toBeNull();
});

test("merging back after an undo does not lead round in a circle", async () => {
  await mergeInto(tag("a"), tag("b"));
  await undo();
  await mergeInto(tag("b"), tag("a"));
  expect(mergedInto("b")).toBe("a");
  await deleteTag(tag("a"));
  expect(mergedInto("b")).toBeNull();
  expect(mergedInto("a")).toBeNull();
});
