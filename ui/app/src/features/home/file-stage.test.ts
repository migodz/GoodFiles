import { expect, test } from "vitest";
import { lengthText } from "./file-stage";

test("the length of a video is as short as it can be", () => {
  expect(lengthText(4_000)).toBe("0:04");
  expect(lengthText(65_400)).toBe("1:05");
  expect(lengthText(3_729_000)).toBe("1:02:09");
});
