import { type Option, Select, TextField } from "@goodfiles/kit";
import { type ReactNode, useState } from "react";
import { useText } from "../../core/environment";
import css from "./rule-card.module.css";
import type { Case, DateFormat, End, Rule, RuleSpec } from "./rules";

interface Props {
  rule: Rule;
  /** Its first field gets the keyboard when the page opens. */
  first: boolean;
  onChange: (spec: RuleSpec) => void;
}

const FORMATS: readonly DateFormat[] = ["20261018", "2026-10-18", "261018"];

export function RuleOptions({ rule, first, onChange }: Props) {
  const { t } = useText();
  const text = (label: string, value: string, change: (value: string) => void, focus = false) => (
    <Field label={t(label)}>
      <TextField
        hideLabel
        size="compact"
        label={t(label)}
        value={value}
        onChange={change}
        {...(focus && { "data-page-focus": true, autoFocus: true })}
      />
    </Field>
  );
  const choice = <T extends string>(
    label: string,
    value: T,
    options: readonly Option<T>[],
    change: (value: T) => void,
  ) => (
    <Field label={t(label)}>
      <Select size="small" label={t(label)} value={value} options={options} onChange={change} />
    </Field>
  );
  const ends: readonly Option<End>[] = [
    { value: "start", label: t("rename.nameStart") },
    { value: "end", label: t("rename.nameEnd") },
  ];
  switch (rule.kind) {
    case "replace":
      return (
        <>
          {text("rename.find", rule.find, (find) => onChange({ ...rule, find }), first)}
          {text("rename.replaceWith", rule.replacement, (replacement) =>
            onChange({ ...rule, replacement }),
          )}
        </>
      );
    case "text":
      return (
        <>
          {text("rename.text", rule.text, (value) => onChange({ ...rule, text: value }))}
          {choice("rename.position", rule.at, ends, (at) => onChange({ ...rule, at }))}
        </>
      );
    case "date":
      return (
        <>
          {choice(
            "rename.format",
            rule.format,
            FORMATS.map((value) => ({ value, label: value })),
            (format) => onChange({ ...rule, format }),
          )}
          {choice("rename.position", rule.at, ends, (at) => onChange({ ...rule, at }))}
        </>
      );
    case "number":
      return (
        <>
          <NumberField
            label={t("rename.numberStart")}
            value={rule.start}
            min={0}
            max={999_999_999}
            onChange={(start) => onChange({ ...rule, start })}
          />
          <NumberField
            label={t("rename.numberDigits")}
            value={rule.digits}
            min={1}
            max={9}
            onChange={(digits) => onChange({ ...rule, digits })}
          />
          {choice("rename.position", rule.at, ends, (at) => onChange({ ...rule, at }))}
        </>
      );
    case "remove":
      return (
        <>
          {choice("rename.position", rule.at, ends, (at) => onChange({ ...rule, at }))}
          <NumberField
            label={t("rename.charCount")}
            value={rule.count}
            min={0}
            max={255}
            onChange={(count) => onChange({ ...rule, count })}
          />
        </>
      );
    case "case": {
      const cases: Case[] =
        rule.part === "name" ? ["lower", "upper", "capitalize"] : ["lower", "upper"];
      return (
        <>
          {choice(
            "rename.caseTarget",
            rule.part,
            [
              { value: "name", label: t("rename.name") },
              { value: "extension", label: t("rename.extension") },
            ],
            (part) => {
              if (part === "name") onChange({ kind: "case", part, to: rule.to });
              else onChange({ kind: "case", part, to: rule.to === "upper" ? "upper" : "lower" });
            },
          )}
          {choice(
            "rename.case",
            rule.to,
            cases.map((value) => ({ value, label: t(`rename.to.${value}`) })),
            (to) => onChange({ ...rule, to } as RuleSpec),
          )}
        </>
      );
    }
  }
}

/** The control repeats the label for screen readers. */
const Field = ({ label, children }: { label: string; children: ReactNode }) => (
  <div className={css.field}>
    <span aria-hidden="true">{label}</span>
    {children}
  </div>
);

interface NumberFieldProps {
  label: string;
  value: number;
  min: number;
  max: number;
  onChange: (value: number) => void;
}

/** A whole number. While it is empty, the last one stays in effect. */
function NumberField({ label, value, min, max, onChange }: NumberFieldProps) {
  const [draft, setDraft] = useState<string | null>(null);
  const set = (next: number) => {
    setDraft(null);
    onChange(Math.min(Math.max(next, min), max));
  };
  return (
    <Field label={label}>
      <TextField
        hideLabel
        size="compact"
        inputMode="numeric"
        role="spinbutton"
        aria-valuenow={value}
        aria-valuemin={min}
        aria-valuemax={max}
        label={label}
        value={draft ?? String(value)}
        onChange={(text) => {
          const digits = text.replace(/\D/g, "").slice(0, String(max).length);
          const next = Number(digits);
          if (digits === "" || next < min) setDraft(digits);
          else set(next);
        }}
        onBlur={() => setDraft(null)}
        onKeyDown={(event) => {
          const by = { ArrowUp: 1, ArrowDown: -1 }[event.key];
          if (!by || event.altKey || event.ctrlKey) return;
          event.preventDefault();
          set(value + by);
        }}
      />
    </Field>
  );
}
