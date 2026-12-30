// What the kinds of rules look like, and one line about each rule.
import {
  CalendarBlank,
  CursorText,
  Hash,
  type Icon,
  MinusSquare,
  TextAa,
  TextT,
} from "@phosphor-icons/react";
import type { Rule, RuleKind } from "./rules";

export const LOOKS: Record<RuleKind, { title: string; icon: Icon; color: string }> = {
  replace: { title: "rename.replace", icon: TextAa, color: "green" },
  text: { title: "rename.addText", icon: CursorText, color: "gray" },
  date: { title: "rename.addDate", icon: CalendarBlank, color: "blue" },
  number: { title: "rename.addNumber", icon: Hash, color: "violet" },
  case: { title: "rename.changeCase", icon: TextT, color: "amber" },
  remove: { title: "rename.removeChars", icon: MinusSquare, color: "rose" },
};

type Text = (key: string, values?: Record<string, string | number>) => string;

/** Empty for a rule that does nothing yet. `taken`: dates are those when pictures were taken. */
export function summaryOf(rule: Rule, t: Text, taken: boolean): string {
  switch (rule.kind) {
    case "replace":
      return rule.find === ""
        ? ""
        : t("rename.replaceSummary", { from: rule.find, to: rule.replacement });
    case "text":
      return rule.text === "" ? "" : t(`rename.addTextSummary.${rule.at}`, { text: rule.text });
    case "date":
      return t(`rename.date${taken ? "Taken" : "Modified"}.${rule.at}`);
    case "number":
      return t(`rename.numberSummary.${rule.at}`, { start: rule.start, digits: rule.digits });
    case "case":
      return t(`rename.caseSummary.${rule.part}.${rule.to}`);
    case "remove":
      return t(`rename.removeSummary.${rule.at}`, { count: rule.count });
  }
}
