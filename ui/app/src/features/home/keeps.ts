// Whether recent files and used folders are written down at all.
import { on } from "../../core/bridge";

const KEEP = "settings.keepRecent";

/** Undefined where no page of the settings offers it yet, and then it is on. */
export const keepsRecent = (settings: Readonly<Record<string, unknown>>): boolean =>
  settings[KEEP] !== false;

/**
 * Tells when it was changed, here or in another window. The host says so once the change is
 * stored. Whoever asks for records earlier, when only the switch has moved, gets the old ones.
 */
export function onKeepsRecent(changed: (keeps: boolean) => void): void {
  on("settings.changed", ({ values, reset }) => {
    if (KEEP in values || reset.includes(KEEP)) changed(keepsRecent(values));
  });
}
