import { useTopDialog } from "@goodfiles/kit";
import { PlugsConnected } from "@phosphor-icons/react";
import { useEffect } from "react";
import { closeNotice, notify } from "../../core/notice";
import { nextOf } from "./queue";
import { openRequest, openWanted, useRequests } from "./requests";
import { shortName, titleOf } from "./texts";

/**
 * Offers one request at a time and opens its dialog. While another dialog is open, both wait.
 * The settings are an exception, like other windows with `data-below-requests`.
 */
export function RequestHost() {
  const top = useTopDialog();
  const isFree = top === null || top.matches("[data-below-requests]");
  const isWanted = useRequests(({ wanted }) => wanted !== null);
  const next = useRequests((state) => (isFree ? nextOf(state) : undefined));
  const Dialog = useRequests((state) => state.Dialog);
  useEffect(() => {
    if (isFree && isWanted) openWanted();
  }, [isFree, isWanted]);
  useEffect(() => {
    if (!next) return;
    const { text, count = 0 } = titleOf(next);
    const id = notify({
      id: `mcp.request.${next.id}`,
      kind: "request",
      icon: PlugsConnected,
      text,
      values: { app: shortName(next.client.name), count },
      action: { text: "mcp.view", run: () => openRequest(next.id) },
    });
    return () => closeNotice(id);
  }, [next]);
  return Dialog && <Dialog />;
}
