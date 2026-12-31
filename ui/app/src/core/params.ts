// Address parameters put the interface into a known state for screenshots and tests:
// ?theme=dark&lang=en&page=folder&path=D:\Work&state=loading&now=2026-12-30T10:00
import type { ResolvedTheme } from "@goodfiles/contracts";
import type { Place, PlaceKind } from "./navigation";

/** Value that a place cannot be shown without. */
const REQUIRED: Partial<Record<PlaceKind, string>> = { folder: "path", tag: "tag", search: "text" };

/** The place in `page` and the parameters named like its fields, for example `path`. */
export function placeIn(params: URLSearchParams): Place | null {
  const kind = params.get("page") as PlaceKind | null;
  const required = kind && REQUIRED[kind];
  if (!kind || (required && !params.get(required))) return null;
  const fields = ["path", "tag", "text"].filter((name) => params.has(name));
  return Object.fromEntries([
    ["kind", kind],
    ...fields.map((name) => [name, params.get(name)]),
  ]) as Place;
}

const params = new URLSearchParams(globalThis.location?.search ?? "");

export const startParams = {
  theme: params.get("theme") as ResolvedTheme | null,
  lang: params.get("lang"),
  place: placeIn(params),
  /** Opens the settings at a section, for example `settings.appearance`. */
  settings: params.get("settings"),
  /** Read by the sample data of each feature, for example `loading`, `empty` or `error`. */
  state: params.get("state"),
  /** Number of rows in the sample folder. */
  rows: Number(params.get("rows") ?? 0),
  now: params.get("now"),
  /** Methods that the sample data answers late, such as `ops.start:800,media.preview:800`. */
  slow: params.get("slow"),
  /** One that does not succeed. */
  fails: params.get("fails"),
  /** Opens the command bar with this text, which can be empty. */
  bar: params.get("bar"),
  /** Shows a sheet of components instead of the window, see core/sheet. */
  sheet: params.get("sheet"),
};

/** Current time; fixed in screenshots. */
export function now(): Date {
  return startParams.now ? new Date(startParams.now) : new Date();
}
