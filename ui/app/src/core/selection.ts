// What is selected on the page, for commands and panels that work on every page with files.
import type { FolderCapabilities, ItemRef, Listing } from "@goodfiles/contracts";
import { create } from "zustand";

type Entry = NonNullable<ReturnType<Listing["entry"]>>;

export interface ItemSelection {
  /** The folder on screen, `null` where the items come from several ones or none is open. */
  folder: string | null;
  /** What is possible in it. */
  capabilities: FolderCapabilities | null;
  count: number;
  /** In the order on screen. Reads them when it is called, so ask for no more than needed. */
  entries: (most?: number) => Entry[];
  /** The same for the host. */
  refs: () => ItemRef[];
}

export const noSelection: ItemSelection = {
  folder: null,
  capabilities: null,
  count: 0,
  entries: () => [],
  refs: () => [],
};

/** Written by the page with the items, and set to `noSelection` when it goes. */
export const useSelection = create<ItemSelection>(() => noSelection);
