import { decodeFrame, type FileKind, Listing } from "@goodfiles/contracts";
import { encodeEntries, encodeOrder } from "@goodfiles/contracts/testing";
import { expect, test } from "vitest";
import { arrangementFor, leadingFolders, mostlyPictures, validSize } from "./store";

function listingOf(...groups: [kind: FileKind, count: number][]): Listing {
  const entries = groups.flatMap(([kind, count]) =>
    Array.from({ length: count }, (_, i) => ({ name: `${kind} ${i}`, kind })),
  );
  const listing = new Listing(1);
  listing.apply(decodeFrame(encodeEntries(1, 1, 0, entries)));
  const order = Uint32Array.from(entries.keys());
  listing.apply(decodeFrame(encodeOrder(1, 1, entries.length, order, true)));
  return listing;
}

test("folders at the beginning are counted", () => {
  expect(leadingFolders(listingOf(["folder", 7], ["image", 3]), true)).toBe(7);
  expect(leadingFolders(listingOf(["folder", 7]), true)).toBe(7);
  expect(leadingFolders(listingOf(["image", 3]), true)).toBe(0);
  expect(leadingFolders(listingOf(["folder", 7], ["image", 3]), false)).toBe(0);
});

test("a folder is one of pictures when more than half of its files are", () => {
  expect(mostlyPictures(listingOf(["folder", 9], ["image", 3], ["text", 2]), 9)).toBe(true);
  expect(mostlyPictures(listingOf(["image", 2], ["text", 2]), 0)).toBe(false);
  expect(mostlyPictures(listingOf(["folder", 2]), 2)).toBe(false);
  expect(mostlyPictures(listingOf(["image", 60_000], ["text", 40_000]), 0)).toBe(true);
  expect(mostlyPictures(listingOf(["image", 40_000], ["text", 60_000]), 0)).toBe(false);
});

test("stored values that cannot be right fall back", () => {
  expect([validSize(9), validSize(-1), validSize("large"), validSize(1)]).toEqual([4, 0, 2, 1]);
  expect(arrangementFor(undefined, "masonry")).toBe("masonry");
  expect(arrangementFor("grid", "masonry")).toBe("grid");
  expect(arrangementFor(undefined, "files")).toBe("rows");
});
