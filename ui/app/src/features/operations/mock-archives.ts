// An archive like the one of the design: 24 files in two folders, 1.6 GB.
import type { ErrorInfo, Operation, Preview } from "@goodfiles/contracts";
import { startParams } from "../../core/params";

const MB = 1024 ** 2;
export const PASSWORD = "autumn";

export const archivePreview = (): Preview => {
  const file = (path: string, size: number) => ({ path, folder: false, size, modifiedMs: null });
  const folder = (path: string) => ({ path, folder: true, size: 0, modifiedMs: null });
  const size = startParams.state === "extract-large" ? 40_000 * MB : 68.25 * MB;
  return {
    kind: "archive",
    truncated: false,
    entries: [
      folder("图片"),
      ...Array.from({ length: 18 }, (_, i) => file(`图片/印刷_${i + 1}.tif`, size)),
      folder("文档"),
      ...Array.from({ length: 6 }, (_, i) => file(`文档/说明_${i + 1}.pdf`, size)),
    ],
  };
};

/** Why an archive cannot be unpacked in these states. */
export function archiveFailure(operation: Operation): ErrorInfo | undefined {
  if (operation.kind !== "extract") return undefined;
  if (startParams.state === "corrupt") return { code: "corrupt" };
  if (startParams.state === "locked-partly") return { code: "passwordRequired" };
  const isLocked =
    /^(password|locked)/.test(startParams.state ?? "") && operation.password !== PASSWORD;
  return isLocked ? { code: "passwordRequired" } : undefined;
}

/** A password takes its time to be checked in the state `locked-slow`. */
export const archiveDelay = (operation: Operation): number =>
  operation.kind === "extract" && operation.password && startParams.state === "locked-slow"
    ? 1500
    : 60;
