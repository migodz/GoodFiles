import { expect, test } from "vitest";
import { keysText } from "./keys";

test("the plus key is a key like others", () => {
  expect(keysText("Ctrl+Shift+Up")).toBe("Ctrl Shift ↑");
  expect(keysText("Ctrl++")).toBe("Ctrl +");
  expect(keysText("Ctrl+-")).toBe("Ctrl −");
});
