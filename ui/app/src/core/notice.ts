// One short message at the bottom of the window, for what has no better place on the page.
import type { MessageValues } from "@goodfiles/i18n";
import { create } from "zustand";
import { HostError } from "./bridge";

export interface Notice {
  kind: "info" | "success" | "error";
  /** Message keys. */
  text: string;
  /** For `text`. */
  values?: MessageValues;
  detail?: string;
  /** One thing to do about it, such as undoing what was done. It closes the notice. */
  action?: { label: string; run: () => void | Promise<void> };
}

interface State {
  /** The last one stays while it fades out. */
  notice: Notice | null;
  open: boolean;
  /** The mouse is on it. It stays, also where it is shown a second time in a dialog. */
  held: boolean;
}

export const useNotice = create<State>(() => ({ notice: null, open: false, held: false }));

export const showNotice = (notice: Notice): void => useNotice.setState({ notice, open: true });
export const closeNotice = (): void => useNotice.setState({ open: false, held: false });
export const holdNotice = (held: boolean): void => useNotice.setState({ held });

/** Says why something failed, after `text` when the reason alone does not tell what. */
export function showError(error: unknown, text?: string): void {
  const code = error instanceof HostError ? error.info.code : "internal";
  if (code === "cancelled") return;
  const reason = `error.${code}`;
  showNotice(text ? { kind: "error", text, detail: reason } : { kind: "error", text: reason });
}
