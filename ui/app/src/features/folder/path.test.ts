import { expect, test } from "vitest";
import { breadcrumbsOf } from "./path";

test.each([
  ["D:\\", ["D:\\"]],
  ["D:\\工作\\画册", ["D:\\", "D:\\工作", "D:\\工作\\画册"]],
  ["\\\\nas\\studio\\2026", ["\\\\nas\\studio", "\\\\nas\\studio\\2026"]],
])("steps of %s", (path, steps) => {
  expect(breadcrumbsOf(path).map((crumb) => crumb.path)).toEqual(steps);
});
