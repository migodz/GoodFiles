import type { FileKind, ItemRef, Preview, SearchHit, SearchResults } from "@goodfiles/contracts";
import { HostError } from "../../core/bridge";
import type { MockHandlers } from "../../core/mock";
import { now, startParams } from "../../core/params";
import { archivePreview } from "../operations/mock-archives";
import { nameOf as nameOfItem, sampleVisual } from "../operations/mock-pictures";
import { sampleMatch } from "./sample-match";

const pictures = import.meta.glob<string>(
  "../../../../../docs/design/assets/samples/{poppy,sunset,lake}.jpg",
  { query: "?url", import: "default", eager: true },
);
const pictureNamed = (name: string) =>
  Object.entries(pictures).find(([path]) => path.endsWith(`/${name}.jpg`))?.[1] ?? null;

const KB = 1024;
const MB = KB * KB;

interface SampleFile {
  path: string;
  kind: FileKind;
  size: number | null;
  modified: string;
  picture?: string;
}

const file = (
  path: string,
  kind: FileKind,
  size: number | null,
  modified: string,
  picture?: string,
): SampleFile => ({ path, kind, size, modified, ...(picture && { picture }) });

/** Best first. */
const files: readonly SampleFile[] = [
  file("D:\\工作\\秋季画册项目\\项目计划书.docx", "document", 1.2 * MB, "2026-12-30T10:42"),
  file("D:\\工作\\归档\\2025\\项目激活清单.xlsx", "spreadsheet", 96 * KB, "2025-09-12T15:20"),
  file("D:\\工作\\参考资料\\新媒介画册.pdf", "pdf", 18.4 * MB, "2026-08-02T09:30"),
  file("D:\\图片\\节气\\小满节画面.png", "image", 5.2 * MB, "2026-05-21T16:05", "poppy"),
  file("D:\\工作\\会议\\厦门交互设计展.pptx", "presentation", 42 * MB, "2026-06-15T11:12"),
  file("D:\\工作\\合同与报价\\XMJH-2026-014.pdf", "pdf", 640 * KB, "2026-03-08T14:00"),
  file("D:\\图片\\2026\\厦门集美海湾.jpg", "image", 7.8 * MB, "2026-06-14T18:47", "sunset"),
  file("D:\\工作\\秋季画册项目\\归档\\摘要_项目计划.docx", "document", 84 * KB, "2026-12-08T10:10"),
  file("D:\\工作\\参考资料\\纸样清单.xlsx", "spreadsheet", 52 * KB, "2026-11-26T17:31"),
  file("D:\\工作\\会议\\展映资料", "folder", null, "2026-10-14T09:00"),
  file("\\\\nas\\studio\\刷新率测试.mp4", "video", 220 * MB, "2026-12-29T20:15"),
  file(
    "D:\\工作\\参考资料\\WQMXPaperSamples_ArtPaperAndTexturedPaper_ColorProofingReference_2026-10_ClientReviewRound3_FinalApproved_v12.pdf",
    "pdf",
    3 * MB,
    "2026-10-02T08:00",
  ),
  ...Array.from({ length: 60 }, (_, i) =>
    file(`D:\\图片\\2026\\山谷 ${i + 1}.jpg`, "image", 6 * MB, "2026-10-20T08:00", "lake"),
  ),
];

const fileAt = (item: ItemRef): SampleFile | undefined =>
  item.kind === "path" ? files.find(({ path }) => path === item.path) : undefined;

function previewOf(found: SampleFile | undefined): Preview {
  if (found?.kind === "document") {
    const sizes = Array.from({ length: 6 }, (): [number, number] => [595, 842]);
    return { kind: "pages", url: page(), sizes, outline: [] };
  }
  const url = found?.picture && pictureNamed(found.picture);
  if (!url) return { kind: "none" };
  const picture = { url, width: 600, height: 400, animated: false };
  return { kind: "image", ...picture, edited: null, replaceable: true, layers: null };
}

const nameOf = (path: string) => path.split("\\").at(-1) ?? path;

function find(text: string): SearchHit[] {
  return files.flatMap(({ path, kind, size, modified }) => {
    const name = nameOf(path);
    const match = sampleMatch(name, text);
    const modifiedMs = new Date(modified).getTime();
    return match ? [{ path, name, kind, size, modifiedMs, ...match, excerpt: null }] : [];
  });
}

const pause = (ms: number) => new Promise((resolve) => setTimeout(resolve, ms));

/** Text that stands on the first page of a sample document. */
const PAGE: readonly [size: number, text: string][] = [
  [18, "秋季画册项目计划书"],
  [10, "版本 1.4　2026 年 12 月 30 日"],
  [12, "一、项目目标"],
  [10, "完成画册《山与水》的拍摄、编辑、设计与"],
  [10, "印刷。全书 48 页，收录秋季风光作品 40 幅。"],
  [12, "二、进度安排"],
  [10, "10 月 18 日至 22 日　　外景拍摄"],
  [10, "11 月　　图片筛选与调色"],
];

function page(): string {
  let y = 24;
  const lines = PAGE.map(([size, text]) => {
    y += size + 10;
    const weight = size > 10 ? 600 : 400;
    return `<text x="28" y="${y}" font-size="${size}" font-weight="${weight}">${text}</text>`;
  });
  const svg = `<svg xmlns="http://www.w3.org/2000/svg" width="536" height="758" viewBox="0 0 268 379" font-family="sans-serif" fill="#2A2825"><rect width="268" height="379" fill="#fff"/>${lines.join("")}</svg>`;
  // What is added to the address is not part of the picture.
  return `data:image/svg+xml,${encodeURIComponent(svg)}#`;
}

let history = ["no-history", "nothing-yet"].includes(startParams.state ?? "")
  ? []
  : ["画册版式", "报价 2026", "扫描件"];
const RECENT = [
  { path: "D:\\工作\\秋季画册项目\\项目计划书.docx", folder: false, kind: "document" as const },
  { path: "D:\\工作\\秋季画册项目\\印刷预算.xlsx", folder: false, kind: "spreadsheet" as const },
  { path: "D:\\工作\\秋季画册项目\\样片", folder: true, kind: "folder" as const },
];
let failures = startParams.state === "search-fails" ? 1 : 0;

/**
 * States, given as `state` in the address: `search-fails` (works on the second try),
 * `search-slow` (each answer takes a second), `no-history`,
 * `nothing-yet` (neither history nor recent files), `preview-slow`, `not-indexed`,
 * `match-slow` (commands and settings are found after 200 ms).
 */
export default {
  "search.query": async ({ id, text, offset, limit }) => {
    if (failures-- > 0) throw new HostError({ code: "internal" });
    if (startParams.state === "search-slow") await pause(1000);
    const hits = find(text);
    const results: SearchResults = {
      id,
      hits: hits.slice(offset, offset + limit),
      total: hits.length,
      elapsedMs: 2,
      more: false,
      incomplete: startParams.state === "not-indexed",
      reading: null,
      skipped: 0,
      ignored: [],
      error: null,
    };
    return results;
  },
  "search.cancel": () => ({}),
  "search.matchTexts": async ({ text, candidates }) => {
    if (startParams.state === "match-slow") await pause(200);
    return {
      matches: candidates.flatMap((name, candidate) => {
        const match = sampleMatch(name, text);
        return match ? [{ candidate, ...match }] : [];
      }),
    };
  },
  "library.searchHistory": ({ limit }) => ({ texts: history.slice(0, limit) }),
  "library.recordSearch": ({ text }, host) => {
    history = [text, ...history.filter((item) => item !== text)];
    const none = { tags: false, favorites: false, recent: false, paths: [], more: false };
    host.emit("library.changed", { ...none, searches: true });
    return {};
  },
  "library.clearSearchHistory": () => {
    history = [];
    return {};
  },
  "library.recent": ({ limit }) => {
    const items = startParams.state === "nothing-yet" ? [] : RECENT;
    return {
      items: items.slice(0, limit).map((item) => ({ ...item, openedMs: now().getTime() })),
      total: items.length,
    };
  },
  "library.recordOpened": () => ({}),
  "shell.open": ({ items: [item] }) => {
    if (item?.kind === "path" && item.path.startsWith("\\\\")) {
      throw new HostError({ code: "notFound", path: item.path });
    }
    return {};
  },
  "media.visuals": ({ items }) => ({
    items: items.map((item) => {
      const found = fileAt(item);
      if (!found) return sampleVisual(item);
      const { picture } = found;
      const url = picture ? pictureNamed(picture) : null;
      return { url, width: 600, height: 400, durationMs: null, approximate: false };
    }),
  }),
  "media.release": () => ({}),
  "media.preview": async ({ item }) => {
    if (startParams.state === "preview-slow") await pause(600);
    const found = fileAt(item);
    const isArchive = !found && nameOfItem(item).endsWith(".zip");
    return { version: "1", preview: isArchive ? archivePreview() : previewOf(found) };
  },
  "media.cancelPreview": () => ({}),
  // For the preview beside the results. Dialogs have a sample of their own.
  ...(startParams.bar !== null && {
    "browse.measure": async ({ measure }) => {
      if (startParams.state === "preview-slow") await pause(600);
      const sums = { files: 21, folders: 3, bytes: 380 * MB, diskBytes: 380 * MB, unreadable: 0 };
      return { measure, ...sums };
    },
  }),
  "browse.stopMeasure": () => ({}),
} satisfies MockHandlers;
