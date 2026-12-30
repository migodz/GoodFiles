import { tip } from "./tooltip";

/** What every control can say about itself besides its name. */
export interface Described {
  /** `id` of an explanation beside it. */
  describedBy?: string | undefined;
  /** It does nothing, but can still be reached with the keyboard, to learn why. */
  disabled?: boolean | undefined;
  /** Why it is not available. */
  reason?: string | undefined;
}

export const describe = ({ describedBy, disabled, reason }: Described) => ({
  "aria-describedby": describedBy,
  // The explanation takes its place where there is one, and then says why itself.
  "aria-description": disabled && !describedBy ? reason : undefined,
  "aria-disabled": disabled || undefined,
  ...(disabled && reason ? tip(reason) : null),
});
