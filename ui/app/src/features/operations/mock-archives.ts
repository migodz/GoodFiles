// An archive like the one of the design: 24 files in two folders, 1.6 GB.
import type { ArchiveEntries, ErrorInfo, Operation, Preview } from "@goodfiles/contracts";
import { startParams } from "../../core/params";

const MB = 1024 ** 2;
export const PASSWORD = "autumn";

const size = () => (startParams.state === "extract-large" ? 40_000 * MB : 68.25 * MB);

export const archivePreview = (): Preview => ({
  kind: "archive",
  files: 24,
  folders: 2,
  bytes: 24 * size(),
  encrypted: false,
  namesEncrypted: false,
});

/** Its two folders. */
export const archiveEntries = (): ArchiveEntries => {
  const folder = (path: string, items: number) => ({
    path,
    items,
    bytes: items * size(),
    modifiedMs: null,
    url: null,
  });
  const entries = [folder("图片", 18), folder("文档", 6)];
  return startParams.state === "one-at-top"
    ? { entries: entries.slice(0, 1), total: 1 }
    : { entries, total: entries.length };
};

/** Why an archive cannot be unpacked in these states. */
export function archiveFailure(operation: Operation): ErrorInfo | undefined {
  if (operation.kind !== "extract") return undefined;
  if (startParams.state === "corrupt") return { code: "corrupt" };
  const isLocked =
    /^(password|locked)/.test(startParams.state ?? "") && operation.password !== PASSWORD;
  return isLocked ? { code: "passwordRequired" } : undefined;
}

/** A password takes its time to be checked in the state `locked-slow`. */
export const archiveDelay = (operation: Operation): number =>
  operation.kind === "extract" && operation.password && startParams.state === "locked-slow"
    ? 1500
    : 60;
