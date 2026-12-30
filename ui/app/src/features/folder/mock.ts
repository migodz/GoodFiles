import type { FileKind } from "@goodfiles/contracts";
import { encodeEntries, encodeOrder, type SampleEntry } from "@goodfiles/contracts/testing";
import { HostError } from "../../core/bridge";
import type { MockHandlers, MockHost } from "../../core/mock";
import { now, startParams } from "../../core/params";

const KB = 1024;
const MB = KB * KB;
const DAY = 86_400_000;

const sample: [name: string, kind: FileKind, size: number, daysAgo: number][] = [
  ["样片", "folder", 0, 1],
  ["版式设计", "folder", 0, 2],
  ["合同与报价", "folder", 0, 4],
  ["归档", "folder", 0, 30],
  ["项目计划书.docx", "document", 1.2 * MB, 0],
  ["印刷预算.xlsx", "spreadsheet", 86 * KB, 1],
  ["画册版式 V3.pdf", "pdf", 24.6 * MB, 2],
  ["封面设计.psd", "design", 312 * MB, 2],
  ["封面备选.png", "image", 8.4 * MB, 2],
  ["拍摄脚本.md", "text", 14 * KB, 4],
  ["采访录音.m4a", "audio", 38.2 * MB, 6],
  ["花絮剪辑.mp4", "video", 486 * MB, 7],
  ["图片清单.json", "code", 22 * KB, 8],
  ["印刷素材.zip", "archive", 1.1 * 1024 * MB, 8],
  ["Brand Guidelines.pptx", "presentation", 18.3 * MB, 400],
];

function entries(): SampleEntry[] {
  if (startParams.state === "empty") return [];
  const count = startParams.rows || sample.length;
  const time = now().getTime();
  return Array.from({ length: count }, (_, i) => {
    const [name, kind, size, days] = sample[i % sample.length] ?? ["", "other", 0, 0];
    const copy = i < sample.length ? name : name.replace(/(\.\w+)?$/, ` ${i}$1`);
    return {
      name: copy,
      kind,
      ...(kind !== "folder" && { size: Math.round(size) }),
      modifiedMs: time - days * DAY,
    };
  });
}

let lastListing = 0;

function send(host: MockHost, listing: number, revision: number): void {
  const all = entries();
  const order = Uint32Array.from(all, (_, i) => i);
  // Folders first, otherwise in the given order.
  order.sort((a, b) => Number(all[b]?.kind === "folder") - Number(all[a]?.kind === "folder"));
  host.frame(encodeEntries(listing, revision, 0, all));
  host.frame(encodeOrder(listing, revision, all.length, order, startParams.state !== "loading"));
}

export default {
  "browse.open": ({ path }, host) => {
    if (startParams.state === "error") throw new HostError({ code: "accessDenied", path });
    const listing = ++lastListing;
    send(host, listing, 1);
    const parts = path.split("\\").filter(Boolean);
    return {
      listing,
      path,
      breadcrumbs: parts.map((label, i) => ({
        label,
        path: i === 0 ? `${label}\\` : parts.slice(0, i + 1).join("\\"),
      })),
      capabilities: { canWrite: true, hasRecycleBin: true, isNetwork: false },
      cachedAtMs: null,
    };
  },
  "browse.refresh": ({ listing }, host) => {
    send(host, listing, 2);
    return {};
  },
  "browse.close": () => ({}),
} satisfies MockHandlers;
