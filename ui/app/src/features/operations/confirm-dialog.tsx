import { Button } from "@goodfiles/kit";
import type { Icon } from "@phosphor-icons/react";
import type { KeyboardEvent, ReactNode } from "react";
import { useText } from "../../core/environment";
import type { Asking } from "./ask";
import { Dialog } from "./dialog";

interface Props {
  asking: Asking;
  title: string;
  description?: string;
  /** What the button does, as a verb. */
  confirm: string;
  icon?: Icon;
  /** It cannot be undone. Enter then presses the other button until the reader moves on. */
  danger?: boolean;
  /** The same, although it is not dangerous enough for a red button. */
  careful?: boolean;
  aside?: ReactNode;
  children?: ReactNode;
}

export function ConfirmDialog(props: Props) {
  const { asking, title, description, confirm, icon, aside, children } = props;
  const { danger = false, careful = danger } = props;
  const { t } = useText();
  const { open, answer } = asking;
  return (
    <Dialog
      open={open}
      title={title}
      description={description}
      width={500}
      onClose={() => answer(false)}
      onSubmit={() => answer(!careful)}
      onKeyDown={moveBetweenButtons}
      note={aside}
      footer={
        <>
          <Button
            size="large"
            {...(careful && { "data-initial-focus": true })}
            onClick={() => answer(false)}
          >
            {t("operations.cancel")}
          </Button>
          <Button
            size="large"
            variant={danger ? "danger" : "primary"}
            {...(icon && { icon })}
            {...(!careful && { "data-initial-focus": true })}
            onClick={() => answer(true)}
          >
            {confirm}
          </Button>
        </>
      }
    >
      {children}
    </Dialog>
  );
}

function moveBetweenButtons(event: KeyboardEvent<HTMLElement>): void {
  if (event.key !== "ArrowLeft" && event.key !== "ArrowRight") return;
  const button = (event.target as Element).closest("button");
  const buttons = button?.parentElement?.querySelectorAll<HTMLElement>(":scope > button") ?? [];
  if (buttons.length > 1) buttons[event.key === "ArrowLeft" ? 0 : buttons.length - 1]?.focus();
}

/** Long names lose their middle, so that the end of the sentence stays in sight. */
export function shortName(name: string): string {
  const letters = [...name];
  if (letters.length <= 48) return name;
  return `${letters.slice(0, 30).join("")}…${letters.slice(-16).join("")}`;
}

export function ElevateDialog({ asking, name }: { asking: Asking; name: string }) {
  const { t } = useText();
  return (
    <ConfirmDialog
      asking={asking}
      title={t("operations.elevate")}
      description={t("operations.elevateHint", { name: shortName(name) })}
      confirm={t("operations.continue")}
    />
  );
}
