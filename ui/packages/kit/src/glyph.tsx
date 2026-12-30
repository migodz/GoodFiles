import type { FileKind } from "@goodfiles/contracts";
import sprite from "./glyphs.svg?raw";

/** Mount once near the root; every `FileGlyph` refers to these drawings. */
export function GlyphSprite() {
  // biome-ignore lint/security/noDangerouslySetInnerHtml: a constant file from this package
  return <div dangerouslySetInnerHTML={{ __html: sprite }} />;
}

export function FileGlyph({ kind, size = 24 }: { kind: FileKind; size?: number }) {
  return (
    <svg width={size} height={size} aria-hidden="true">
      <use href={`#gf-${kind}`} />
    </svg>
  );
}
