import { expect, test, vi } from "vitest";
import { navigate, useNavigation } from "../../../core/navigation";
import type { TagItem } from "./layout";

// The host never answers.
vi.mock("../../../core/bridge", async (original) => ({
  ...(await original<object>()),
  on: () => () => undefined,
  call: () => new Promise(() => undefined),
}));
const { openSelected } = await import("./store");

const item = (path: string, kind: TagItem["kind"]) =>
  ({ path, kind, state: "available" }) as unknown as TagItem;

test("folders open at once, and do not wait for the files that open with them", () => {
  const open = vi.spyOn(navigate, "openTab");
  const before = useNavigation.getState().tabs.length;
  void openSelected({ items: [item("D:\\a.txt", "text"), item("D:\\b", "folder")] });
  expect(open).toHaveBeenCalledWith({ kind: "folder", path: "D:\\b" });
  expect(useNavigation.getState().tabs).toHaveLength(before + 1);
});
