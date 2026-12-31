// The tags that can be chosen.
import type { Tag } from "@goodfiles/contracts";
import { create } from "zustand";
import { call, on } from "../../core/bridge";

interface Tags {
  tags: readonly Tag[];
  loaded: boolean;
}

export const useTags = create<Tags>(() => ({ tags: [], loaded: false }));

const load = () =>
  call("library.tags").then(
    ({ tags }) => useTags.setState({ tags, loaded: true }),
    // Those from before stay.
    () => undefined,
  );

let followed = false;

/** Reads them the first time that they are needed, and follows them from then on. */
export function followTags(): void {
  if (!followed) {
    on("library.changed", ({ tags }) => {
      if (tags) void load();
    });
  }
  followed = true;
  // Again, when it failed the last time.
  if (!useTags.getState().loaded) void load();
}
