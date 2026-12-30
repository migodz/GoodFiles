// One short message at the bottom of the window, for what has no better place on the page.
import { create } from "zustand";
import { HostError } from "./bridge";

export interface Notice {
  kind: "info" | "error";
  /** Message keys. */
  text: string;
  detail?: string;
}

/** The last notice stays while it fades out. */
export const useNotice = create<{ notice: Notice | null; open: boolean }>(() => ({
  notice: null,
  open: false,
}));

export const showNotice = (notice: Notice): void => useNotice.setState({ notice, open: true });
export const closeNotice = (): void => useNotice.setState({ open: false });

/** Says why something failed, after `text` when the reason alone does not tell what. */
export function showError(error: unknown, text?: string): void {
  const code = error instanceof HostError ? error.info.code : "internal";
  if (code === "cancelled") return;
  const reason = `error.${code}`;
  showNotice(text ? { kind: "error", text, detail: reason } : { kind: "error", text: reason });
}
