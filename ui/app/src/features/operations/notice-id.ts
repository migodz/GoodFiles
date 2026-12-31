import type { TaskId } from "@goodfiles/contracts";
import { on } from "../../core/bridge";
import { navigate } from "../../core/navigation";

const PREFIX = "transfer-";
/** All notices about one operation take the same place. */
export const noticeId = (task: TaskId): string => `${PREFIX}${task}`;

/** Those of Windows can still be there from before. */
export const followNotifications = (): void => {
  on("shell.notificationActivated", ({ id }) => {
    if (id.startsWith(PREFIX)) navigate.to({ kind: "transfers" });
  });
};
