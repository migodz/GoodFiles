import type { Anchor } from "@goodfiles/kit";
import { create } from "zustand";

/** The menu that a command has opened. */
interface Opened {
  paths: readonly string[];
  anchor: Anchor;
  /** Another one for each time. */
  count: number;
}

export const useOpened = create<{ opened: Opened | null }>(() => ({ opened: null }));
