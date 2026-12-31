import { useEffect, useState } from "react";
import { keepFocus } from "../../core/focus";
import { ChangesDialog } from "./changes-dialog";
import { ConnectDialog } from "./connect-dialog";
import { useRequests } from "./requests";

/**
 * The notice that the dialog was opened from is gone when it closes. The keyboard goes on in the
 * window below, or in the page.
 */
function giveBackFocus(): void {
  requestAnimationFrame(() => {
    // The browser takes it from the closed dialog only later.
    const at = document.activeElement as HTMLElement | null;
    if (at?.closest("dialog:not([open])")) at.blur();
    if (document.activeElement !== document.body) return;
    const below = [...document.querySelectorAll("dialog[open][data-below-requests]")].at(-1);
    const tab = below?.querySelector<HTMLElement>("[role='tab'][aria-selected='true']");
    if (tab) tab.focus({ preventScroll: true });
    else keepFocus();
  });
}

/** The request that the user has opened. It stays while its dialog fades out. */
export function RequestDialog() {
  const request = useRequests(({ waiting, shown }) => waiting.find(({ id }) => id === shown));
  const [last, setLast] = useState(request);
  if (request && request !== last) setLast(request);
  const open = request !== undefined;
  useEffect(() => {
    if (open) return giveBackFocus;
  }, [open]);
  if (!last) return null;
  const { plan } = last;
  return plan ? (
    <ChangesDialog key={last.id} approval={last} changes={plan.changes} open={open} />
  ) : (
    <ConnectDialog key={last.id} approval={last} open={open} />
  );
}
