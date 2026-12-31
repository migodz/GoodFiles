import type { TextRange } from "@goodfiles/contracts";
import type { ReactNode } from "react";
import css from "./file-name.module.css";
import { tip } from "./tooltip";

interface Props {
  name: string;
  /** Includes the dot; drawn lighter. Empty for folders. */
  extension?: string;
  /** Matched parts of `name`, sorted and not overlapping. */
  highlights?: readonly TextRange[];
}

export function FileName({ name, extension = "", highlights = [] }: Props) {
  const stem = name.length - extension.length;
  return (
    <span data-file-name className={css.name} {...tip(name, { cut: true })}>
      <span className={css.stem}>{marked(name, 0, stem, highlights)}</span>
      {extension && (
        <span className={css.extension}>{marked(name, stem, name.length, highlights)}</span>
      )}
    </span>
  );
}

function marked(text: string, from: number, to: number, ranges: readonly TextRange[]): ReactNode {
  const parts: ReactNode[] = [];
  let at = from;
  for (const range of ranges) {
    const start = Math.max(range.start, at);
    const end = Math.min(range.end, to);
    if (start >= end) continue;
    parts.push(text.slice(at, start), <mark key={start}>{text.slice(start, end)}</mark>);
    at = end;
  }
  if (parts.length === 0) return text.slice(from, to);
  parts.push(text.slice(at, to));
  return parts;
}
