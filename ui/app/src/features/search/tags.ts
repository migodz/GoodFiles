// The tags that can be chosen.
import type { Tag } from "@goodfiles/contracts";
import { create } from "zustand";
import { call, on } from "../../core/bridge";

export const useTags = create<{ tags: readonly Tag[] }>(() => ({ tags: [] }));

const load = () =>
  call("library.tags").then(
    ({ tags }) => useTags.setState({ tags }),
    // Those from before stay.
    () => undefined,
  );

let followed = false;

/** Reads them the first time that they are needed, and follows them from then on. */
export function followTags(): void {
  if (followed) return;
  followed = true;
  on("library.changed", ({ tags }) => {
    if (tags) void load();
  });
  void load();
}
