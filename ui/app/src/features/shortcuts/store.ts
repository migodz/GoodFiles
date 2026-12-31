import type { ComponentType } from "react";
import { create } from "zustand";
import { openSettings } from "../settings/store";

export const SECTION = "shortcuts.keyboard";
/** `id` of the search on the page of the settings. */
export const FIND = "shortcuts.find";

interface State {
  open: boolean;
  /** Read when it is asked for the first time. */
  Sheet: ComponentType | null;
}

export const useSheet = create<State>(() => ({ open: false, Sheet: null }));

export async function openSheet(): Promise<void> {
  const { ShortcutSheet } = await import("./sheet");
  useSheet.setState({ open: true, Sheet: ShortcutSheet });
}

export const closeSheet = (): void => useSheet.setState({ open: false });

/** From the list to where the shortcuts can be changed. */
export function customize(): Promise<void> {
  closeSheet();
  return openSettings(SECTION, FIND);
}
