import { readFileSync } from "node:fs";
import { expect, test } from "vitest";
import { Attribute, decodeFrame, Listing } from "./listing";
import { encodeEntries } from "./testing";

const fixture = (name: string) => {
  const url = new URL(`../../../../crates/contracts/fixtures/${name}.bin`, import.meta.url);
  const bytes = readFileSync(url);
  return bytes.buffer.slice(bytes.byteOffset, bytes.byteOffset + bytes.byteLength) as ArrayBuffer;
};

test("rows written by the host are read in display order", () => {
  const listing = new Listing(7);
  expect(listing.apply(decodeFrame(fixture("listing-entries")))).toBe(true);
  expect(listing.apply(decodeFrame(fixture("listing-order")))).toBe(true);
  expect(listing.rows).toBe(3);
  expect(listing.complete).toBe(true);
  expect(listing.entryAt(0)).toMatchObject({
    name: "样片",
    kind: "folder",
    size: null,
    createdMs: null,
    attributes: Attribute.hasChildren,
  });
  expect(listing.entryAt(1)).toMatchObject({ name: "README", extension: "", size: 0 });
  expect(listing.entryAt(2)).toMatchObject({
    id: 1,
    name: "画册版式 V3.pdf",
    extension: ".pdf",
    kind: "pdf",
    size: 25_794_970,
  });
  expect(listing.entryAt(3)).toBeNull();
});

test("frames of another folder and outdated orders are ignored", () => {
  const order = decodeFrame(fixture("listing-order"));
  expect(new Listing(8).apply(order)).toBe(false);
  const listing = new Listing(7);
  listing.apply({ ...order, revision: 5 });
  expect(listing.apply(order)).toBe(false);
});

test("entries read earlier do not replace newer ones when they arrive late", () => {
  const entries = (revision: number, first: number, names: string[]) =>
    decodeFrame(
      encodeEntries(
        1,
        revision,
        first,
        names.map((name) => ({ name, kind: "text" as const })),
      ),
    );
  const listing = new Listing(1);
  expect(listing.apply(entries(2, 0, ["new a", "new b"]))).toBe(true);
  expect(listing.apply(entries(1, 0, ["old a", "old b"]))).toBe(false);
  // Only the part that is not known yet is taken from an older frame.
  expect(listing.apply(entries(1, 1, ["old b", "old c"]))).toBe(true);
  expect([0, 1, 2].map((id) => listing.entry(id)?.name)).toEqual(["new a", "new b", "old c"]);
});
