// Asks before something that cannot be undone, or that needs a decision.
import type { MessageValues } from "@goodfiles/i18n";
import { ConfirmDialog } from "@goodfiles/kit";
import { create } from "zustand";
import { useText } from "./environment";

export interface Question {
  /** Message keys. The title asks, the description says what follows. */
  title: string;
  description?: string;
  /** For both. */
  values?: MessageValues;
  /** Message key of a verb, such as `Delete`. */
  confirm: string;
  /** It cannot be undone: the button is red, and Enter cancels. */
  danger?: boolean;
}

interface Asked extends Question {
  answer: (yes: boolean) => void;
}

const useQuestions = create<{ asked: readonly Asked[] }>(() => ({ asked: [] }));

/** `if (await confirm({ title: "trash.emptyAll", confirm: "trash.empty", danger: true })) …` */
export const confirm = (question: Question): Promise<boolean> =>
  new Promise((answer) => {
    useQuestions.setState(({ asked }) => ({ asked: [...asked, { ...question, answer }] }));
  });

/** Shows them one after the other. */
export function Questions() {
  const { t } = useText();
  const [question] = useQuestions(({ asked }) => asked);
  const answer = (yes: boolean) => {
    useQuestions.setState(({ asked }) => ({ asked: asked.slice(1) }));
    question?.answer(yes);
  };
  const { title = "", description, values, confirm: verb = "", danger = false } = question ?? {};
  return (
    <ConfirmDialog
      open={question !== undefined}
      title={t(title, values)}
      description={description && t(description, values)}
      confirm={t(verb)}
      cancel={t("common.cancel")}
      danger={danger}
      onConfirm={() => answer(true)}
      onClose={() => answer(false)}
    />
  );
}
