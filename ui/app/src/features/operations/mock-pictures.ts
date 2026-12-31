import type { ItemRef, VisualInfo } from "@goodfiles/contracts";
import { useFolder } from "../folder/store";

/** How a name begins, the picture that is shown for it, and the size of the original. */
export const samplePictures: [start: string, sample: string, width?: number, height?: number][] =
  [];

const files = import.meta.glob<string>("../../../../../docs/design/assets/samples/*.jpg", {
  eager: true,
  import: "default",
  query: "?url",
});

/** Of an entry only while its folder is on screen. */
export const nameOf = (item: ItemRef): string =>
  item.kind === "path"
    ? (item.path.split("\\").at(-1) ?? "")
    : (useFolder.getState().listing?.entry(item.entry)?.name ?? "");

export function sampleVisual(item: ItemRef): VisualInfo {
  const name = nameOf(item);
  const [, sample, width = 900, height = 600] =
    samplePictures.find(([start]) => name.startsWith(start)) ?? [];
  const url = Object.entries(files).find(([path]) => path.endsWith(`/${sample}.jpg`))?.[1] ?? null;
  return { url, width, height, durationMs: null, approximate: false };
}
