// Address parameters put the interface into a known state for screenshots and tests:
// ?theme=dark&lang=en&page=folder&path=D:\Work&state=loading&now=2026-12-30T10:00
import type { ResolvedTheme } from "@goodfiles/contracts";

const params = new URLSearchParams(globalThis.location?.search ?? "");

export const startParams = {
  theme: params.get("theme") as ResolvedTheme | null,
  lang: params.get("lang"),
  page: params.get("page"),
  path: params.get("path"),
  /** Read by the sample data of each feature, for example `loading`, `empty` or `error`. */
  state: params.get("state"),
  /** Number of rows in the sample folder. */
  rows: Number(params.get("rows") ?? 0),
  now: params.get("now"),
};

/** Current time; fixed in screenshots. */
export function now(): Date {
  return startParams.now ? new Date(startParams.now) : new Date();
}
