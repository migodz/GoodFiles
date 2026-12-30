import type { FileKind } from "@goodfiles/contracts";
import tokens from "@goodfiles/tokens/tokens.json";
import css from "./glyph.module.css";
import drawings from "./glyphs.svg?raw";

/** Side of one drawing, as in its `viewBox`. */
const SIDE = 32;

const symbols = Array.from(
  drawings.matchAll(/<symbol id="gf-(\w+)"[^>]*>(.*?)<\/symbol>/gs),
  ([, kind = "", content = ""]) => ({ kind, content }),
);
const places = new Map(symbols.map(({ kind }, place) => [kind, place]));

/** All drawings of a theme below each other. Pictures see no variables of the page. */
function pictureOf(theme: "light" | "dark"): string {
  const colors: Record<string, { light: string; dark: string } | undefined> = tokens.color;
  const height = symbols.length * SIDE;
  const parts = symbols.map(({ content }, place) => {
    const filled = content.replace(/var\(--([\w-]+)\)/g, (_, name) => colors[name]?.[theme] ?? "");
    return `<g transform="translate(0 ${place * SIDE})">${filled}</g>`;
  });
  const size = `width="${SIDE}" height="${height}" viewBox="0 0 ${SIDE} ${height}"`;
  const text = `<svg xmlns="http://www.w3.org/2000/svg" ${size}>${parts.join("")}</svg>`;
  return `url("data:image/svg+xml,${encodeURIComponent(text)}")`;
}

/** Not as a variable: every row would read the whole text again whenever its style changes. */
const pictures =
  `[data-glyph]{background-image:${pictureOf("light")}}` +
  `:root[data-theme="dark"] [data-glyph]{background-image:${pictureOf("dark")}}`;

/** Mount once near the root; every `FileGlyph` shows a part of these pictures. */
export function GlyphSprite() {
  return <style>{pictures}</style>;
}

/**
 * A part of one picture, not a drawing in the page: `<use>` copies all elements of a drawing
 * for every row, and again whenever a row changes, which was most of the memory that scrolling
 * and dragging the scroll bar took.
 */
export function FileGlyph({ kind, size = 24 }: { kind: FileKind; size?: number }) {
  return (
    <span
      aria-hidden="true"
      data-glyph={kind}
      className={css.glyph}
      style={{
        width: size,
        height: size,
        backgroundSize: `${size}px ${size * symbols.length}px`,
        backgroundPosition: `0 ${-(places.get(kind) ?? 0) * size}px`,
      }}
    />
  );
}
