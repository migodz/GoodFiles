import { expect, test } from "vitest";
import { nameInPath } from "./path";

test("an unpaired surrogate is written as in crates/contracts/src/path.rs", () => {
  expect(nameInPath("a\uD83D")).toBe("a<D83D>");
  expect(nameInPath("\uDE00\uD83DD")).toBe("<DE00><D83D>D");
  expect(nameInPath("样片 😀.txt")).toBe("样片 😀.txt");
});
