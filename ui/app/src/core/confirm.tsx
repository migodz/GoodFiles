// Asks before something that cannot be undone, or that needs a decision.
import type { MessageValues } from "@goodfiles/i18n";
import { ConfirmDialog } from "@goodfiles/kit";
import type { Icon } from "@phosphor-icons/react";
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
  /** Message key, where `Cancel` could mean both answers: `Continue the transfer`. */
  cancel?: string;
  /** Of what is confirmed. */
  icon?: Icon;
  /** It cannot be undone: the button is red, and Enter cancels. */
  danger?: boolean;
}

interface Asked extends Question {
  id: number;
  answer: (yes: boolean) => void;
}

interface State {
  asked: readonly Asked[];
  /** Fades out while the next one appears. */
  answered: Asked | null;
}

const useQuestions = create<State>(() => ({ asked: [], answered: null }));
let last = 0;

/**
 * `if (await confirm({ title: "trash.emptyAll", confirm: "trash.empty", danger: true })) …`
 * For more than two answers, use a `Dialog`.
 */
export const confirm = (question: Question): Promise<boolean> =>
  new Promise((answer) => {
    last += 1;
    const next = { ...question, id: last, answer };
    useQuestions.setState(({ asked }) => ({ asked: [...asked, next] }));
  });

function answer(question: Asked, yes: boolean): void {
  useQuestions.setState(({ asked }) => ({
    asked: asked.filter((each) => each !== question),
    answered: question,
  }));
  question.answer(yes);
}

/** Shows them one after the other. Each is a dialog of its own and starts at its own button. */
export function Questions() {
  const { asked, answered } = useQuestions();
  const [current] = asked;
  return [answered, current].map(
    (question) =>
      question && <Asking key={question.id} question={question} open={question === current} />,
  );
}

function Asking({ question, open }: { question: Asked; open: boolean }) {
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
