import { tip } from "@goodfiles/kit";
import { useLayoutEffect, useRef, useState } from "react";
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
  const whole = useRef<HTMLSpanElement>(null);
  const [folded, setFolded] = useState(false);
  // biome-ignore lint/correctness/useExhaustiveDependencies: another path has another width
  useLayoutEffect(() => {
    const measure = () => {
      if (box.current && whole.current) {
        setFolded(whole.current.offsetWidth > box.current.clientWidth);
      }
    };
    measure();
    const observer = new ResizeObserver(measure);
    if (box.current) observer.observe(box.current);
    return () => observer.disconnect();
  }, [path]);
  return (
    <span ref={box} className={css.path} {...(folded && tip(path))}>
      <span ref={whole} id={id} className={css.whole} aria-hidden="true">
        {path}
      </span>
      {folded ? foldPath(path) : path}
    </span>
  );
}
