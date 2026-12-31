import { FileName } from "@goodfiles/kit";
import { CloudSlash, LockSimple } from "@phosphor-icons/react";
import { useId } from "react";
import { useText } from "../../core/environment";
import { summaries, visuals } from "./answers";
import css from "./folder-tile.module.css";
import { useAnswer } from "./lookup";
import { Block } from "./outlines";
import { nameParts } from "./paths";
import { Picture } from "./picture";

/** Width of the drawing below, and where its folder ends at the top. */
const DRAWN = 168.3;
const OUTLINE = `M0 11.1Q0 0 11.1 0H53.9C62.3 0 63.1 9.3 71.5 9.3H157.2Q${DRAWN} 9.3 ${DRAWN} 20.4V120H0Z`;

const ICONS: Partial<Record<string, typeof LockSimple>> = {
  accessDenied: LockSimple,
  offline: CloudSlash,
};

interface Props {
  path: string;
  /** Width in which it is drawn. */
  width: number;
  /** Lower, for a list that needs the room. */
  low?: boolean;
}

/** A large folder with some of its files looking out, its name, and how many items it has. */
export function FolderTile({ path, width, low = false }: Props) {
  const { number } = useText();
  const gradient = useId();
  const summary = useAnswer(summaries, path);
  const code = summary && "error" in summary ? summary.error : null;
  const found = summary && "items" in summary ? summary : null;
  const Glyph = ICONS[code ?? ""];
  // They stand twice in the drawing: sharp above, and blurred behind the front.
  const papers = found?.samples
    .slice(0, 3)
    .map((sample, index, { length }) => (
      <Paper key={sample} path={sample} place={`${length}-${index + 1}`} width={width} />
    ));
  return (
    <>
      <span className={css.art} data-low={low || undefined} aria-hidden="true">
        <span className={css.back}>
          <svg
            viewBox={`0 0 ${DRAWN} 108.9`}
            preserveAspectRatio="xMidYMin slice"
            aria-hidden="true"
          >
            <linearGradient id={gradient} gradientUnits="userSpaceOnUse" x2="0" y2="108.9">
              <stop offset="0" stopColor="var(--folder-back-top)" />
              <stop offset="1" stopColor="var(--folder-back-bottom)" />
            </linearGradient>
            <path fill={`url(#${gradient})`} d={OUTLINE} />
          </svg>
        </span>
        <span className={css.above}>
          <span className={css.papers}>{papers}</span>
        </span>
        <span className={css.front}>
          <span className={css.behind}>{papers}</span>
          <span className={css.glass} />
          {Glyph && <Glyph className={css.reason} size={20} />}
        </span>
        <span className={css.ring} />
      </span>
      <span className={css.text} data-away={(code !== null && code !== "unavailable") || undefined}>
        <span className={css.name}>
          <FileName name={nameParts(path, true).name} />
        </span>
        <span className={css.count}>{found && number(found.items)}</span>
      </span>
    </>
  );
}

/** Has the size of the tile and stands in its place while its folder is not known. */
export function FolderOutline({ low = false }: { low?: boolean }) {
  return (
    <>
      <span className={css.art} data-low={low || undefined}>
        <Block className={css.outline} />
      </span>
      <span className={css.text} data-outline>
        <Block width="46%" />
      </span>
    </>
  );
}

function Paper({ path, place, width }: { path: string; place: string; width: number }) {
  const visual = useAnswer(visuals, path);
  if (!visual?.url) return null;
  const wide = visual.width > visual.height;
  return (
    <span className={css.paper} data-place={place} data-wide={wide || undefined}>
      <Picture visual={visual} width={width * (wide ? 0.6 : 0.42)} className={css.picture} />
    </span>
  );
}
