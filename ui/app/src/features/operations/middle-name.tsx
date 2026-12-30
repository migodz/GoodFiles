import { tip } from "@goodfiles/kit";
import css from "./middle-name.module.css";

/** Characters that always stay at the end, besides the extension. */
const LAST = 2;

interface Props {
  name: string;
  /** For the tooltip, in place of the name. */
  path?: string | undefined;
}

/** The name of a file that loses its middle, not its end, when there is little room. */
export function MiddleName({ name, path }: Props) {
  const dot = name.lastIndexOf(".");
  const at = Math.max((dot > 0 ? dot : name.length) - LAST, 0);
  return (
    <span className={css.name} {...tip(path ?? name, { cut: !path })}>
      <span className={css.start}>{name.slice(0, at)}</span>
      <span className={css.end}>{name.slice(at)}</span>
    </span>
  );
}
