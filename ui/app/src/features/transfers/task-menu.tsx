import type { OperationStatus } from "@goodfiles/contracts";
import { Menu } from "@goodfiles/kit";
import { X } from "@phosphor-icons/react";
import { type MouseEvent, type ReactNode, useState } from "react";
import { useText } from "../../core/environment";
import { pauseTask, resumeTask } from "./actions";
import { askToCancel, askToCancelAll } from "./cancelling";
import { PauseFilled, PlayFilled } from "./icons";

interface Place {
  x: number;
  y: number;
  /** From the keyboard the first entry is chosen at once, and with the mouse the menu decides. */
  start: "first" | undefined;
}

/** Where a menu opens: at the pointer, or below the row when it is opened with the keyboard. */
export function placeOfMenu(event: MouseEvent<HTMLElement>): Place {
  event.preventDefault();
  if (event.button === 2) return { x: event.clientX, y: event.clientY, start: undefined };
  const box = event.currentTarget.getBoundingClientRect();
  return { x: box.left + 44, y: box.bottom - 8, start: "first" };
}

/** The handler for the row of a task, and its menu. */
export function useTaskMenu(
  status: OperationStatus,
  name: string,
): [open: (event: MouseEvent<HTMLElement>) => void, menu: ReactNode] {
  const { t } = useText();
  const [place, setPlace] = useState<Place | null>(null);
  const paused = status.state === "paused";
  const menu = place && (
    <Menu
      label={name}
      anchor={place}
      start={place.start}
      onClose={() => setPlace(null)}
      entries={[
        {
          id: "pause",
          label: t(paused ? "transfers.resume" : "transfers.pause"),
          icon: paused ? PlayFilled : PauseFilled,
          onSelect: () => void (paused ? resumeTask(status.task) : pauseTask(status.task)),
        },
        "divider",
        {
          id: "cancel",
          label: t("transfers.cancel"),
          icon: X,
          onSelect: () => void askToCancel(status.task),
        },
        {
          id: "cancelAll",
          label: t("transfers.cancelAll"),
          icon: <span />,
          onSelect: () => void askToCancelAll(),
        },
      ]}
    />
  );
  return [(event) => setPlace(placeOfMenu(event)), menu];
}
