import { ConfirmDialog } from "@goodfiles/kit";
import { type Asked, answer } from "./confirm";
import { useText } from "./environment";

/** One that `confirm` asks. */
export function Asking({ question, open }: { question: Asked; open: boolean }) {
  const { t } = useText();
  const { title, description, values, icon, danger = false } = question;
  return (
    <ConfirmDialog
      open={open}
      title={t(title, values)}
      description={description && t(description, values)}
      confirm={t(question.confirm)}
      cancel={t(question.cancel ?? "common.cancel")}
      icon={icon}
      danger={danger}
      onConfirm={() => answer(question, true)}
      onClose={() => answer(question, false)}
    />
  );
}
