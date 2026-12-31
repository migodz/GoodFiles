import { List } from "@phosphor-icons/react";
import { expect, test, vi } from "vitest";
import { type FolderView, installFeatures } from "../../core/feature";

vi.stubGlobal("addEventListener", () => undefined);
const { folderViews, viewFor } = await import("./views");

const view = (id: string, order: number): FolderView => ({
  id,
  order,
  icon: List,
  component: () => null,
});

test("the views of all features stand in their order", () => {
  installFeatures([
    { id: "a", folderViews: [view("a.timeline", 4), view("a.list", 1)] },
    { id: "b", folderViews: [view("b.gallery", 2)] },
  ]);
  expect(folderViews().map(({ id }) => id)).toEqual(["a.list", "b.gallery", "a.timeline"]);
});

test("a chosen view comes before the usual one, and one that is gone does not count", () => {
  expect(viewFor("a.timeline", "gallery")?.id).toBe("a.timeline");
  expect(viewFor("c.gone", "gallery")?.id).toBe("b.gallery");
  expect(viewFor(undefined, "columns")?.id).toBe("a.list");
  installFeatures([]);
  expect(viewFor(undefined, "list")).toBeUndefined();
});
