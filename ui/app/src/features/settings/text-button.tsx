import { ignoreHeldKey, tip } from "@goodfiles/kit";
import type { MouseEvent, ReactNode } from "react";
import css from "./text-button.module.css";

interface Props {
  onClick: () => void;
  /** Why it is not available. */
  reason?: string | undefined;
  /** What it started is still going on. */
  busy?: boolean;
  /** `id` of what it belongs to. */
  describedBy?: string;
  children: ReactNode;
}

/** An action within a line of text, in the size of that text. */
export function TextButton({ onClick, reason, busy, describedBy, children }: Props) {
  const unavailable = reason !== undefined;
  return (
    <button
      type="button"
      className={css.button}
      aria-disabled={unavailable || undefined}
      aria-description={reason}
      aria-describedby={describedBy}
      aria-busy={busy || undefined}
      {...(unavailable && tip(reason))}
      onKeyDown={ignoreHeldKey}
      onClick={(event: MouseEvent) => {
        // The text around it can belong to another control.
        event.stopPropagation();
        if (!unavailable && !busy) onClick();
      }}
    >
      {children}
    </button>
  );
}
