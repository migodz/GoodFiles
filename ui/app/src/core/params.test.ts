import { expect, test } from "vitest";
import { placeIn } from "./params";

const place = (query: string) => placeIn(new URLSearchParams(query));

test("the address can name every kind of place", () => {
  expect(place("page=folder&path=D:\\A%26B")).toEqual({ kind: "folder", path: "D:\\A&B" });
  expect(place("page=search&text=hcbs")).toEqual({ kind: "search", text: "hcbs" });
  expect(place("page=tag&tag=urgent")).toEqual({ kind: "tag", tag: "urgent" });
  expect(place("page=recent")).toEqual({ kind: "recent" });
});

test("a place without what it needs is ignored", () => {
  expect(place("page=folder")).toBeNull();
  expect(place("lang=en")).toBeNull();
});
