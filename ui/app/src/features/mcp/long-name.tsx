import { tip } from "@goodfiles/kit";
import css from "./long-name.module.css";
import { nameParts } from "./texts";

/**
 * A name on one line. Where it does not fit, its end stays, because names often differ there.
 * `id` belongs to the whole name, which would be read out in pieces otherwise.
 */
export function LongName(props: { id?: string; name: string; folder?: boolean }) {
  const { id, name, folder = false } = props;
  const [start, end, extension] = nameParts(name, folder);
  return (
    <bdi className={css.name} {...tip(name, { cut: true })}>
      {id && (
        <span id={id} hidden>
          {name}
        </span>
      )}
      <span className={css.start}>{start}</span>
      <span>{end}</span>
      <span className={css.extension}>{extension}</span>
    </bdi>
  );
}
