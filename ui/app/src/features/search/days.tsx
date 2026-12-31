import { Button, TextField } from "@goodfiles/kit";
import { WarningCircle } from "@phosphor-icons/react";
import { type MouseEvent, useRef, useState } from "react";
import { useText } from "../../core/environment";
import { now } from "../../core/params";
import { type Between, isReversed } from "./conditions";
import { dayFrom, dayText } from "./day-text";
import css from "./days.module.css";

const PARTS = ["from", "to"] as const;

/** What is said about a field that loses the keyboard would move the buttons under the press. */
const keepField = (event: MouseEvent) => event.preventDefault();

interface Props {
  value: Between;
  onChange: (value: Between | null) => void;
  onDone: () => void;
}

/** Two days, which are used as soon as both can be. */
export function Days({ value, onChange, onDone }: Props) {
  const { t, locale } = useText();
  const [typed, setTyped] = useState<Between>(() => ({
    from: dayText(value.from, locale),
    to: dayText(value.to, locale),
  }));
  /** Those that were left without a day in them. Before that, one can still become a day. */
  const [wrong, setWrong] = useState<readonly (keyof Between)[]>([]);
  const reversed = isReversed(value);
  const problem =
    wrong.length > 0
      ? t("search.modified.invalid")
      : reversed
        ? t("search.modified.reversed")
        : null;

  /** Enter and the loss of the keyboard both settle the days, before either is drawn. */
  const used = useRef(value);
  const use = (days: Between) => {
    const { from, to } = used.current;
    if (days.from === from && days.to === to) return;
    used.current = days;
    onChange(days);
  };
  const type = (part: keyof Between, text: string) => {
    setTyped({ ...typed, [part]: text });
    // It is right as soon as it can be a day, also when its year is still to come.
    if (dayFrom(text, true) !== null) setWrong(wrong.filter((each) => each !== part));
    use({ ...value, [part]: dayFrom(text, false) ?? "" });
  };
  /** What was typed in these is all that there will be. */
  const settle = (parts: readonly (keyof Between)[]): boolean => {
    const days = { ...value };
    const texts = { ...typed };
    const still = wrong.filter((part) => !parts.includes(part));
    for (const part of parts) {
      const day = dayFrom(typed[part], true, part === "to" ? days.from : "");
      if (day === null) still.push(part);
      else texts[part] = dayText(day, locale);
      days[part] = day ?? "";
    }
    setTyped(texts);
    setWrong(still);
    use(days);
    return still.length === 0 && !isReversed(days);
  };
  const example = `${now().getFullYear()}-01-31`;
  return (
    <div className={css.days}>
      {PARTS.map((part) => (
        <TextField
          key={part}
          size="compact"
          label={t(`search.modified.${part}`)}
          placeholder={dayText(example, locale)}
          value={typed[part]}
          onChange={(text) => type(part, text)}
          onFocus={({ target }) => target.select()}
          onBlur={() => settle([part])}
          onSubmit={() => settle(PARTS) && onDone()}
          // What is wrong stands below both.
          error={wrong.includes(part) || (reversed && part === "to") ? "" : undefined}
        />
      ))}
      {problem && (
        <p role="alert" className={css.wrong}>
          <WarningCircle size={14} aria-hidden />
          {problem}
        </p>
      )}
      <div className={css.buttons}>
        <Button
          variant="ghost"
          size="compact"
          onMouseDown={keepField}
          onClick={() => {
            used.current = { from: "", to: "" };
            setTyped({ from: "", to: "" });
            setWrong([]);
            onChange(null);
          }}
        >
          {t("search.modified.clear")}
        </Button>
        <Button
          variant="primary"
          size="compact"
          disabled={problem !== null}
          reason={problem ?? undefined}
          onMouseDown={keepField}
          onClick={() => settle(PARTS) && onDone()}
        >
          {t("search.modified.done")}
        </Button>
      </div>
    </div>
  );
}
