import { Button, Dialog } from "@goodfiles/kit";
import { useEffect, useRef } from "react";
import { useText } from "../../core/environment";
import { listOf } from "./consent";
import { type Decision, useDialogs } from "./dialogs";
import css from "./dialogs.module.css";

/** The second click of a double-click comes sooner. */
const SETTLES_MS = 500;

/** Asks what AI may read. Nothing is read before the answer. */
export function ConsentDialog() {
  const text = useText();
  const { t } = text;
  const question = useDialogs(({ questions }) => questions[0]);
  const since = useRef(0);
  // biome-ignore lint/correctness/useExhaustiveDependencies: each question has its own time
  useEffect(() => {
    since.current = performance.now();
  }, [question?.id]);
  const answer = (decision: Decision) => {
    // A click that was meant for the question before does not allow this one.
    const tooSoon = question?.again && performance.now() - since.current < SETTLES_MS;
    if (decision === "deny" || !tooSoon) question?.answer(decision);
  };
  const { title, scope = [], lines = [] } = question ?? {};
  const categories = scope.length > 0 && listOf(scope, text);
  const said = [
    ...(categories ? [{ text: "ai.consent.scope", values: { categories } }] : []),
    ...lines,
  ];
  return (
    <Dialog
      open={question !== undefined}
      width={500}
      title={title ? t(title.text, title.values) : ""}
      description={said.map(({ text, values }) => (
        <span key={text} className={css.line}>
          {t(text, values)}
        </span>
      ))}
      onClose={() => answer("deny")}
      onSubmit={() => answer("once")}
      footer={
        <>
          <Button size="large" onClick={() => answer("deny")}>
            {t("ai.consent.deny")}
          </Button>
          <Button size="large" onClick={() => answer("always")}>
            {t("ai.consent.always")}
          </Button>
          <Button type="submit" size="large" variant="primary">
            {t("ai.consent.once")}
          </Button>
        </>
      }
    />
  );
}
