import type { OperationStatus } from "@goodfiles/contracts";
import { IconButton } from "@goodfiles/kit";
import { X } from "@phosphor-icons/react";
import { type KeyboardEvent, useState } from "react";
import { useText } from "../../core/environment";
import { cancelTask, pauseTask, resumeTask } from "./actions";
import { PauseFilled, PlayFilled } from "./icons";
import css from "./task-buttons.module.css";

interface Props {
  status: OperationStatus;
  /** With an outline, in the card of the main task. */
  large?: boolean;
}

/** One stop for the Tab key; the arrow keys go from one button to the other. */
export function TaskButtons({ status, large = false }: Props) {
  const { t } = useText();
  const [stop, setStop] = useState(0);
  const paused = status.state === "paused";
  const onKeyDown = (event: KeyboardEvent<HTMLElement>) => {
    const to = { ArrowLeft: 0, ArrowRight: 1 }[event.key];
    if (to === undefined || event.altKey || event.ctrlKey) return;
    event.preventDefault();
    setStop(to);
    event.currentTarget.querySelectorAll("button")[to]?.focus();
  };
  return (
    // biome-ignore lint/a11y/noStaticElementInteractions: moves between the buttons inside
    <span className={css.buttons} data-large={large || undefined} onKeyDown={onKeyDown}>
      <IconButton
        icon={paused ? PlayFilled : PauseFilled}
        size={large ? 17 : 16}
        label={t(paused ? "transfers.resume" : "transfers.pause")}
        tabIndex={stop === 0 ? 0 : -1}
        data-page-focus={large || undefined}
        onFocus={() => setStop(0)}
        onClick={() => (paused ? resumeTask(status.task) : pauseTask(status.task))}
      />
      <IconButton
        icon={X}
        size={large ? 16 : 15}
        label={t("transfers.cancel")}
        tabIndex={stop === 1 ? 0 : -1}
        onFocus={() => setStop(1)}
        onClick={() => cancelTask(status.task)}
      />
    </span>
  );
}
