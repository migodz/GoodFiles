import type { TagColor } from "@goodfiles/contracts";
import { CaretDown, Check, X } from "@phosphor-icons/react";
import type { ReactNode } from "react";
import { ignoreHeldKey } from "./button";
import css from "./tag.module.css";

/** A tag on a file. With `onClick` it leads to all files that have it. */
export function TagLabel(props: { color: TagColor; children: ReactNode; onClick?: () => void }) {
  const { color, children, onClick } = props;
  return onClick ? (
    <button
      type="button"
      className={css.tag}
      data-color={color}
      onKeyDown={ignoreHeldKey}
      onClick={onClick}
    >
      {children}
    </button>
  ) : (
    <span className={css.tag} data-color={color}>
      {children}
    </span>
  );
}

/** The colour of a tag beside its name, in the sidebar and in menus. */
export const TagDot = ({ color }: { color: TagColor }) => (
  <span aria-hidden="true" className={css.dot} data-color={color} />
);

interface ChipProps {
  /**
   * `filter` narrows a search and goes away with a press once it is set, `single` is one of
   * several choices, `multiple` any number of them.
   */
  kind: "filter" | "single" | "multiple";
  selected: boolean;
  onClick: () => void;
  children: ReactNode;
}

export function Chip({ kind, selected, onClick, children }: ChipProps) {
  return (
    <button
      type="button"
      className={css.chip}
      data-kind={kind}
      aria-pressed={selected}
      onKeyDown={ignoreHeldKey}
      onClick={onClick}
    >
      {kind === "multiple" && selected && <Check size={12} weight="bold" aria-hidden />}
      {children}
      {kind === "filter" &&
        (selected ? <X size={11} aria-hidden /> : <CaretDown size={11} aria-hidden />)}
    </button>
  );
}
