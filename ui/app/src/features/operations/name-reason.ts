import { useMemo } from "react";
import { useText } from "../../core/environment";
import { FORBIDDEN, LONGEST_NAME, type NameProblem } from "./names";

/** Says what is wrong with a name, and what to do. */
export function useNameReason(): (problem: NameProblem | "taken", name: string) => string {
  const { t } = useText();
  return useMemo(
    () => (problem, name) =>
      t(`operations.name.${problem}`, {
        name,
        characters: FORBIDDEN,
        max: LONGEST_NAME,
        count: name.length,
      }),
    [t],
  );
}
