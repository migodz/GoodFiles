import type { PermissionEntry, Rights } from "@goodfiles/contracts";
import { expect, test } from "vitest";
import { accountsOf, blankIn, changesOf, compare, detailsOf, shared, valuesOf } from "./model";

const facts = { readOnly: false, hidden: null };

test("only what was changed is saved, and spaces around a text are no change", () => {
  const before = valuesOf("a.pdf", facts, [
    { field: "title", value: "Autumn" },
    { field: "authors", value: ["A", "B"] },
  ]);
  expect(before).toMatchObject({ hidden: null, title: "Autumn", authors: "A; B", rating: null });
  expect(changesOf(before, { ...before, title: "Autumn " })).toEqual({});
  expect(changesOf(before, { ...before, hidden: true })).toEqual({ hidden: true });
  expect(detailsOf({ authors: "A；B ; " })).toEqual([{ field: "authors", value: ["A", "B"] }]);
  expect(detailsOf({ title: "", rating: 0 })).toEqual([
    { field: "title", value: "" },
    { field: "rating", value: 0 },
  ]);
});

test("what several files do not share is left blank", () => {
  const blank = blankIn(["title", "rating", "authors"]);
  expect(blank({ field: "title", value: "A" })).toEqual({ field: "title", value: "" });
  expect(blank({ field: "authors", value: ["A"] })).toEqual({ field: "authors", value: [] });
  expect(blank({ field: "rating", value: 4 })).toEqual({ field: "rating", value: 0 });
  expect(blank({ field: "copyright", value: "A" })).toEqual({ field: "copyright", value: "A" });
});

test("an account counts only with what it may do in every item", () => {
  const list = (full: boolean, name = "Users") => [{ name, full, modify: true, read: true }];
  expect(shared([list(true), list(false)])).toEqual(list(false));
  expect(shared([list(true), list(true, "Admins")])).toEqual([]);
  expect(shared([])).toEqual([]);
});

const entry = (name: string, rights: Rights, change: Partial<PermissionEntry> = {}) => ({
  name,
  rights,
  allow: true,
  inherited: true,
  here: true,
  contents: true,
  ...change,
});

test("a user has one line, and what is refused counts more", () => {
  const entries = [
    entry("Users", "readAndExecute"),
    entry("Users", "modify", { here: false }),
    entry("Admins", "fullControl"),
    entry("Guest", "fullControl"),
    entry("Guest", "modify", { allow: false }),
    entry("Nobody", "special"),
  ];
  expect(accountsOf({ entries })).toEqual([
    { name: "Users", full: false, modify: false, read: true },
    { name: "Admins", full: true, modify: true, read: true },
    { name: "Guest", full: false, modify: false, read: true },
    { name: "Nobody", full: false, modify: false, read: false },
  ]);
});

test("a pasted checksum is compared with the one of its algorithm alone", () => {
  const values = { md5: "d41d8cd98f00b204e9800998ecf8427e" };
  expect(compare(" D41D8CD9 8F00B204 E9800998 ECF8427E\n", values)).toBe(true);
  expect(compare("e41d8cd98f00b204e9800998ecf8427e", values)).toBe(false);
  const value = values.md5;
  expect(compare(`${value} *画册版式 V3.pdf`, values)).toBe(true);
  expect(compare(`MD5: ${value}`, values)).toBe(true);
  expect(compare(`MD5 (setup.exe) = ${value.toUpperCase()}`, values)).toBe(true);
  expect(compare(`${"0".repeat(32)}  setup.exe`, values)).toBe(false);
  // Its value was never worked out.
  expect(compare("0".repeat(64), values)).toBeNull();
  // No algorithm has so few digits.
  expect(compare("d41d", values)).toBe(false);
  expect(compare("", values)).toBeNull();
  expect(compare("d41d", {})).toBeNull();
});
