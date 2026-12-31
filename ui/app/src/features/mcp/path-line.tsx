import { tip } from "@goodfiles/kit";
import { useLayoutEffect, useRef, useState } from "react";
import css from "./path-line.module.css";
import { pathForms } from "./texts";

interface Props {
  path: string;
  /** For the `describedBy` of a control or a dialog, which then says the whole path. */
  id?: string | undefined;
  /** The message that the path stands in. */
  text?: (path: string) => string;
}

/** A path on one line. Where it does not fit, as little as possible of its middle is left out. */
export function PathLine({ path, id, text = (whole) => whole }: Props) {
  const box = useRef<HTMLSpanElement>(null);
  const trial = useRef<HTMLSpanElement>(null);
  const [form, setForm] = useState(path);
  const whole = text(path);
  // biome-ignore lint/correctness/useExhaustiveDependencies: another text has another width
  useLayoutEffect(() => {
    const [line, measured] = [box.current, trial.current];
    if (!line || !measured) return;
    const forms = pathForms(path);
    const fit = () => {
      const fits = forms.find((each) => {
        measured.textContent = text(each);
        return measured.offsetWidth <= line.clientWidth;
      });
      measured.textContent = "";
      setForm(fits ?? forms.at(-1) ?? path);
    };
    fit();
    const observer = new ResizeObserver(fit);
    observer.observe(line);
    return () => observer.disconnect();
  }, [whole]);
  return (
    <span ref={box} className={css.line} {...tip(form === path ? undefined : path)}>
      <span id={id} hidden>
        {whole}
      </span>
      <span ref={trial} className={css.trial} aria-hidden="true" />
      <span className={css.shown}>{text(form)}</span>
    </span>
  );
}
