import { expect, test } from "vitest";
import { shortName } from "../../core/short-name";
import { fit } from "./fit";
import { foldPath } from "./paths";

/** Every letter is one wide. */
const widthOf = (text: string) => text.length;
const moved = (room: number) =>
  `Moved “${shortName("Notes about the pictures of the lake 01.docx", room)}” to “${shortName("Archive", room)}”`;

test("a text that fits stays as it is", () => {
  expect(fit(moved, 80, widthOf)).toBe(moved(Number.POSITIVE_INFINITY));
});

test("only the names give way, and use all the room there is", () => {
  const text = fit(moved, 50, widthOf);
  expect(text).toBe("Moved “Notes about the pi…e 01.docx” to “Archive”");
  expect(text.length).toBeLessThanOrEqual(50);
});

test("in a path the folder itself stays, and the one around it gives way", () => {
  const path = "D:\\Work\\Archive\\Contracts and quotations\\Passports";
  const say = (room: number) => (room === Number.POSITIVE_INFINITY ? path : foldPath(path, room));
  expect(fit(say, 40, widthOf)).toBe("D:\\…\\Contracts and quotations\\Passports");
  expect(fit(say, 30, widthOf)).toBe("D:\\…\\Contracts…tions\\Passports");
});
