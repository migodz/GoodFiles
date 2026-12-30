import type { ItemRef, VisualInfo } from "@goodfiles/contracts";

/** How a name begins, the picture that is shown for it, and the size of the original. */
export const samplePictures: [start: string, sample: string, width?: number, height?: number][] =
  [];

const files = import.meta.glob<string>("../../../../../docs/design/assets/samples/*.jpg", {
  eager: true,
  import: "default",
  query: "?url",
});

export function sampleVisual(item: ItemRef): VisualInfo {
  const name = item.kind === "path" ? (item.path.split("\\").at(-1) ?? "") : "";
  const [, sample, width = 900, height = 600] =
    samplePictures.find(([start]) => name.startsWith(start)) ?? [];
  const url = Object.entries(files).find(([path]) => path.endsWith(`/${sample}.jpg`))?.[1] ?? null;
  return { url, width, height, durationMs: null };
}
