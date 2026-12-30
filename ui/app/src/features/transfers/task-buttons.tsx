import type { OperationStatus } from "@goodfiles/contracts";
import { IconButton } from "@goodfiles/kit";
import { X } from "@phosphor-icons/react";
import { useText } from "../../core/environment";
import { KeyGroup } from "../operations/key-group";
import { pauseTask, resumeTask } from "./actions";
import { askToCancel } from "./cancelling";
import { PauseFilled, PlayFilled } from "./icons";
import css from "./task-buttons.module.css";

interface Props {
  status: OperationStatus;
  /** With an outline, in the card of the main task. */
  large?: boolean;
}

export function TaskButtons({ status, large = false }: Props) {
  const { t } = useText();
  const paused = status.state === "paused";
  return (
    <KeyGroup className={css.buttons} data-large={large || undefined}>
      <IconButton
        icon={paused ? PlayFilled : PauseFilled}
        size={large ? 17 : 16}
        label={t(paused ? "transfers.resume" : "transfers.pause")}
        data-page-focus={large || undefined}
        onClick={() => (paused ? resumeTask(status.task) : pauseTask(status.task))}
      />
      <IconButton
        icon={X}
        size={large ? 16 : 15}
        label={t("transfers.cancel")}
        onClick={() => void askToCancel(status.task)}
      />
    </KeyGroup>
  );
}
