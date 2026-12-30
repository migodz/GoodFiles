// What the host knows about single files and folders, shared by the pages that show cards.
import type { ErrorCode, FolderSummary, ItemDetails, VisualInfo } from "@goodfiles/contracts";
import { call, HostError } from "../../core/bridge";
import { createLookup } from "./lookup";
import { pathKey, rootOf } from "./paths";

/** The picture of a file. Without one, its type icon stays. */
export const visuals = createLookup<VisualInfo>({
  group: rootOf,
  ask: async (paths) =>
    (await call("media.visuals", { items: paths.map((path) => ({ kind: "path", path })) })).items,
  failed: () => ({ url: null, width: 0, height: 0, durationMs: null }),
});

/** Whether a file is still there. Unknown when that cannot be found out. */
export const details = createLookup<ItemDetails>({
  group: rootOf,
  ask: async (paths) => (await call("browse.itemDetails", { paths: [...paths] })).items,
});

type Summary = FolderSummary | { error: ErrorCode };

export const summaries = createLookup<Summary>({
  group: pathKey,
  ask: ([path = ""]) => call("browse.folderSummary", { path }).then((summary) => [summary]),
  failed: (error) => ({ error: error instanceof HostError ? error.info.code : "internal" }),
});

/** A page is left. The next one asks again, because files change meanwhile. */
export function renewAnswers(): void {
  for (const answers of [visuals, details, summaries]) answers.renew();
}
