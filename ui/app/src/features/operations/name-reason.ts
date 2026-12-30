import { useMemo } from "react";
import { useEnvironment, useText } from "../../core/environment";
import { FORBIDDEN, LONGEST_NAME, type NameProblem } from "./names";

type Translate = ReturnType<typeof useText>["t"];
type Reason = (problem: NameProblem | "taken", name: string) => string;

const reasonIn =
  (t: Translate): Reason =>
  (problem, name) =>
    t(`operations.name.${problem}`, {
      name,
      characters: FORBIDDEN,
      max: LONGEST_NAME,
      count: name.length,
    });

/** Says what is wrong with a name, and what to do. */
export function useNameReason(): Reason {
  const { t } = useText();
  return useMemo(() => reasonIn(t), [t]);
}

/** The same outside of what is drawn. */
export const nameReason: Reason = (...about) =>
  reasonIn(useEnvironment.getState().translator.t)(...about);
