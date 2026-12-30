import type { FileKind, OperationStatus } from "@goodfiles/contracts";
import { FileGlyph } from "@goodfiles/kit";
import { ArrowRight } from "@phosphor-icons/react";
import { PathText } from "../operations/path-text";
import { parentPath } from "../operations/paths";
import css from "./route.module.css";

/** Where the items come from and where they go. */
export function Route({ operation }: { operation: OperationStatus["operation"] }) {
  const { kind, source, target } = operation;
  // An archive beside its files needs no more than its name.
  const beside = kind === "compress" && target && parentPath(target) === source;
  return (
    <span className={css.route}>
      {source && <PathText path={source} />}
      {source && target && <ArrowRight className={css.arrow} size={13} aria-hidden />}
      {target &&
        (beside ? (
          <span className={css.name} title={target}>
            {target.split("\\").at(-1)}
          </span>
        ) : (
          <PathText path={target} />
        ))}
    </span>
  );
}

/** The contract does not tell the kind of the first item yet. */
function glyphOf({ operation, totalItems }: OperationStatus): FileKind {
  if (operation.kind === "compress" || operation.kind === "extract") return "archive";
  const named = /\.\w{1,8}$/.test(operation.sample ?? "");
  return totalItems === 1 && named ? "other" : "folder";
}

export const TaskGlyph = ({ status, size }: { status: OperationStatus; size: number }) => (
  <span className={css.glyph}>
    <FileGlyph kind={glyphOf(status)} size={size} />
  </span>
);
