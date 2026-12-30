import { readFileSync } from "node:fs";
import { expect, test } from "vitest";
import { Attribute, decodeFrame, type EntriesFrame, Listing } from "./listing";
import { encodeEntries, encodeOrder } from "./testing";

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

test("items of an earlier visit are found by their names in a large folder", () => {
  const count = 100_000;
  const listing = new Listing(1);
  const all = Array.from({ length: count }, (_, i) => ({
    name: `照片_${i}.jpg`,
    kind: "image" as const,
  }));
  listing.apply(decodeFrame(encodeEntries(1, 1, 0, all)));
  const order = Uint32Array.from(all, (_, i) => count - 1 - i);
  listing.apply(decodeFrame(encodeOrder(1, 1, count, order, true)));

  const names = listing.names(Uint32Array.of(5, 77_777));
  expect(names).toEqual(new Set(["照片_5.jpg", "照片_77777.jpg"]));
  expect([...listing.find(names)]).toEqual([77_777, 5]);
  expect(listing.find(new Set(["照片.jpg"]))).toHaveLength(0);
  expect(listing.find(listing.names(listing.ids()))).toHaveLength(count);
  expect(listing.has("照片_77777.JPG")).toBe(true);
  expect(listing.has("照片_100000.jpg")).toBe(false);
  expect(listing.kinds(Uint32Array.of(5, 77_777))).toEqual(new Set(["image"]));
  expect(listing.kinds(listing.ids()).size).toBe(1);
});

test("the memory of replaced and closed entries is given back at once", () => {
  const entries = (revision: number, name: string) =>
    decodeFrame(encodeEntries(1, revision, 0, [{ name, kind: "text" }])) as EntriesFrame;
  const listing = new Listing(1);
  const [first, second] = [entries(1, "a"), entries(2, "b")];
  listing.apply(first);
  listing.apply(second);
  expect(first.names.buffer.byteLength).toBe(0);
  expect(listing.entry(0)?.name).toBe("b");
  listing.close();
  expect(second.names.buffer.byteLength).toBe(0);
  expect(listing.entry(0)).toBeNull();
  // The host may have sent more before it heard that the folder is closed.
  expect(listing.apply(entries(3, "c"))).toBe(false);
  expect(listing.entry(0)).toBeNull();
});

test("whether a name is taken does not depend on the letter case", () => {
  const listing = new Listing(1);
  const named = (names: string[]) =>
    listing.apply(
      decodeFrame(
        encodeEntries(
          1,
          1,
          0,
          names.map((name) => ({ name, kind: "other" as const })),
        ),
      ),
    );
  const show = (order: number[]) =>
    listing.apply(decodeFrame(encodeOrder(1, 1, 2, Uint32Array.from(order), true)));
  named(["Readme.MD", "ÉTÉ"]);
  show([1]);
  expect(listing.has("été")).toBe(true);
  expect(listing.has("ét")).toBe(false);
  // Not among what is shown.
  expect(listing.has("readme.md")).toBe(false);
  show([0, 1]);
  expect(listing.has("readme.md")).toBe(true);
  // One letter that becomes two in lower case, before another name.
  named(["İzmir", "Readme.MD"]);
  expect(listing.has("README.md")).toBe(true);
  expect(listing.has("İZMIR")).toBe(true);
});
