import { Button, TextField } from "@goodfiles/kit";
import { WarningCircle } from "@phosphor-icons/react";
import { useState } from "react";
import { useText } from "../../core/environment";
import { now } from "../../core/params";
import { type Between, isReversed } from "./conditions";
import { dayFrom, dayText } from "./day-text";
import css from "./days.module.css";

const PARTS = ["from", "to"] as const;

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

  const type = (part: keyof Between, text: string) => {
    setTyped({ ...typed, [part]: text });
    const day = dayFrom(text, false);
    if (day !== null) setWrong(wrong.filter((each) => each !== part));
    onChange({ ...value, [part]: day ?? "" });
  };
  /** What was typed in these is all that there will be. */
  const settle = (parts: readonly (keyof Between)[]): boolean => {
    const days = { ...value };
    const texts = { ...typed };
    const still = wrong.filter((part) => !parts.includes(part));
    for (const part of parts) {
      const day = dayFrom(typed[part], true);
      if (day === null) still.push(part);
      else texts[part] = dayText(day, locale);
      days[part] = day ?? "";
    }
    setTyped(texts);
    setWrong(still);
    if (days.from !== value.from || days.to !== value.to) onChange(days);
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
          onClick={() => {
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
          onClick={() => settle(PARTS) && onDone()}
        >
          {t("search.modified.done")}
        </Button>
      </div>
    </div>
  );
}
