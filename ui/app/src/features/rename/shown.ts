import { create } from "zustand";

interface Shown {
  apply: () => void;
  close: () => void;
}

/** What the shortcuts work on: the page that is on screen. */
export const useShown = create<{ page: Shown | null }>(() => ({ page: null }));

export const isShown = (): boolean => useShown.getState().page !== null;
