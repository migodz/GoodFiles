import { tip } from "@goodfiles/kit";
import { useRef } from "react";
import { useFitted } from "./fit";
import css from "./folder-path.module.css";
import { foldPath } from "./paths";

interface Props {
  path: string;
  /** For the `describedBy` of a control, which then says the whole path. */
  id: string;
}

/** A path as Windows writes it. Where it does not fit, its middle is left out. */
export function FolderPath({ path, id }: Props) {
  const box = useRef<HTMLSpanElement>(null);
  const folded = useFitted(box, path, (room) =>
    room === Number.POSITIVE_INFINITY ? path : foldPath(path, room),
  );
  return (
    <span ref={box} className={css.path} {...(folded !== null && tip(path))}>
      <span id={id} hidden>
        {path}
      </span>
      {folded ?? path}
    </span>
  );
}
