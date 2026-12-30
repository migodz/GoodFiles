import type { FileKind, OperationSummary } from "@goodfiles/contracts";
import { FileGlyph, tip } from "@goodfiles/kit";
import { ArrowRight } from "@phosphor-icons/react";
import { PathText } from "../operations/path-text";
import { parentPath } from "../operations/paths";
import css from "./route.module.css";

/** Where the items come from and where they go. */
export function Route({ operation }: { operation: OperationSummary }) {
  const { kind, source, target } = operation;
  // An archive beside its files needs no more than its name.
  const beside = kind === "compress" && target && parentPath(target) === source;
  return (
    <span className={css.route}>
      {source && <PathText path={source} />}
      {source && target && <ArrowRight className={css.arrow} size={13} aria-hidden />}
      {target &&
        (beside ? (
          <span className={css.name} {...tip(target)}>
            {target.split("\\").at(-1)}
          </span>
        ) : (
          <PathText path={target} />
        ))}
    </span>
  );
}

/** Several items look like a folder. */
function glyphOf({ kind, sampleKind, chosenItems }: OperationSummary): FileKind {
  if (kind === "compress" || kind === "extract") return "archive";
  return (chosenItems <= 1 && sampleKind) || "folder";
}

interface GlyphProps {
  operation: OperationSummary;
  size: number;
}

export const OperationGlyph = ({ operation, size }: GlyphProps) => (
  <span className={css.glyph}>
    <FileGlyph kind={glyphOf(operation)} size={size} />
  </span>
);
