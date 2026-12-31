import type { FileKind, VisualInfo } from "@goodfiles/contracts";
import { FileGlyph } from "@goodfiles/kit";
import { FileDashed, Play } from "@phosphor-icons/react";
import { visuals } from "./answers";
import css from "./file-stage.module.css";
import { useAnswer } from "./lookup";
import { Picture } from "./picture";

/** The top of a page can be read. A sheet, a slide or a photograph is better seen as a whole. */
const PAGES: ReadonlySet<FileKind> = new Set(["document", "text", "code"]);
/** How much of the width a page takes, and the most that suits the height of the ground. */
const PAGE = 0.6;
const WIDEST = 240;
/** What is shown as a whole has this size at least, and grows with the pages beside it. */
const WIDE = 204;
const HIGH = 140;
const HIGHEST = 148;

/** Width of something with these proportions that is shown as a whole. */
function fitting(ratio: number, width: number): number {
  const wide = Math.max(WIDE, Math.min(width * PAGE, WIDEST));
  const high = Math.min((wide * HIGH) / WIDE, HIGHEST);
  return Math.min(wide, high * ratio, width - 30);
}

/** `1:05` or `1:02:09`. */
export function lengthText(ms: number): string {
  const seconds = Math.round(ms / 1000);
  const parts = [Math.floor(seconds / 3600), Math.floor(seconds / 60) % 60, seconds % 60];
  const [first = 0, ...rest] = parts[0] === 0 ? parts.slice(1) : parts;
  return [first, ...rest.map((part) => String(part).padStart(2, "0"))].join(":");
}

const isKnown = (visual: VisualInfo | undefined): visual is VisualInfo =>
  visual !== undefined && visual.width > 0 && visual.height > 0;

/** What a file looks like, on a ground of its own. `width` is that of the ground. */
export function FileStage(props: {
  path: string;
  kind: FileKind;
  width: number;
  missing: boolean;
}) {
  const { path, kind, width, missing } = props;
  const visual = useAnswer(visuals, missing ? null : path);
  const glyph = <FileGlyph kind={kind} size={48} />;
  if (missing || !visual?.url || !isKnown(visual)) {
    return (
      <span className={css.stage}>
        {missing ? <FileDashed className={css.missing} size={48} aria-hidden /> : glyph}
      </span>
    );
  }
  const ratio = visual.width / visual.height;
  const [shown, wide] =
    kind === "video"
      ? (["fill", Math.max(width, 168 * ratio)] as const)
      : PAGES.has(kind)
        ? (["page", Math.min(width * PAGE, WIDEST)] as const)
        : (["fit", fitting(ratio, width)] as const);
  return (
    <span className={css.stage} data-shown={shown}>
      <Picture
        visual={visual}
        width={wide}
        className={css.picture}
        style={shown === "fill" ? {} : { width: wide, aspectRatio: ratio }}
      >
        <span className={css.waiting}>{glyph}</span>
      </Picture>
      {kind === "video" && (
        <>
          <span className={css.play}>
            <Play size={18} weight="fill" aria-hidden />
          </span>
          {visual.durationMs !== null && (
            <span className={css.length}>{lengthText(visual.durationMs)}</span>
          )}
        </>
      )}
    </span>
  );
}
