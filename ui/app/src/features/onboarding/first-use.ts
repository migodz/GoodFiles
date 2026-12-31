// Whether the first use is shown. All of its pages are read only then, so that every later start
// goes without them.
import type { ComponentType } from "react";
import { create } from "zustand";
import { showError } from "../../core/notice";
import { nothingStored, useSettings } from "../../core/settings";

/** Stored as `false` with the first choice, and as `true` in the end. */
export const DONE = "onboarding.done";

interface State {
  open: boolean;
  /** `null` until it has been read. */
  Steps: ComponentType | null;
}

export const useFirstUse = create<State>(() => ({ open: false, Steps: null }));

export const leaveFirstUse = (): void => useFirstUse.setState({ open: false });

/** Before the first drawing, so that the window behind it does not show up in between. */
export async function startFirstUse(): Promise<void> {
  const done = useSettings.getState()[DONE];
  if (done === undefined ? !nothingStored() : done) return;
  useFirstUse.setState({ open: true });
  // In another window.
  useSettings.subscribe((all) => all[DONE] === true && leaveFirstUse());
  try {
    useFirstUse.setState({ Steps: (await import("./steps")).Steps });
  } catch (error) {
    // The application can be used without it, and the next start tries again.
    leaveFirstUse();
    showError(error);
  }
}
