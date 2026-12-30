import type { Location } from "@goodfiles/contracts";
import { expect, test } from "vitest";
import { locationAt, locationOf } from "./locations";

const items = ["D:\\", "\\\\nas\\studio", "D:\\OneDrive"].map((path) => ({ path }) as Location);

test("a folder belongs to the innermost location around it", () => {
  expect(locationOf("d:\\工作\\画册", items)?.path).toBe("D:\\");
  expect(locationOf("D:\\OneDrive\\图片", items)?.path).toBe("D:\\OneDrive");
  expect(locationOf("D:\\OneDrive 2", items)?.path).toBe("D:\\");
  expect(locationOf("\\\\nas\\studio2", items)).toBeUndefined();
});

test("only the root itself has the name of the location", () => {
  expect(locationAt("D:", items)?.path).toBe("D:\\");
  expect(locationAt("\\\\NAS\\studio\\", items)?.path).toBe("\\\\nas\\studio");
  expect(locationAt("D:\\工作", items)).toBeUndefined();
});
