import type {
  FileKind,
  IndexedLocation,
  IndexState,
  IndexStatus,
  ItemRef,
  Preview,
  SearchFilters,
  SearchHit,
  SearchResults,
  Tag,
} from "@goodfiles/contracts";
import { HostError } from "../../core/bridge";
import type { MockHandlers, MockHost } from "../../core/mock";
import { now, startParams } from "../../core/params";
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

const tags: readonly Tag[] = [
  { id: "review", name: "待审核", color: "amber", sidebar: true },
  { id: "final", name: "已定稿", color: "green", sidebar: true },
  { id: "print", name: "印刷", color: "rose", sidebar: true },
];
/** Files that have tags. */
const TAGGED: Record<string, readonly string[]> = {
  "项目计划书.docx": ["review"],
  "XMJH-2026-014.pdf": ["final"],
  "纸样清单.xlsx": ["print"],
};

/** What is written in files: the page, and a passage. */
const PASSAGES: Record<string, readonly [page: number | null, text: string]> = {
  "项目计划书.docx": [
    4,
    "印刷用纸：内页选用 150 克艺术纸，封面选用 300 克特种纸，纸张样品于 10 月确认。",
  ],
  "新媒介画册.pdf": [12, "不同纸张对色彩的还原程度存在差异，打样时应使用与正式印刷相同的纸张。"],
  "纸样清单.xlsx": [null, "纸张名称、克重、供应商、报价日期"],
  "XMJH-2026-014.pdf": [
    2,
    "乙方应在合同签订后的 10 个工作日内提供全部纸张样品，并保证批量供货的纸张与样品一致。",
  ],
};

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

function meets({ path, kind, modified }: SampleFile, filters: SearchFilters): boolean {
  const { within, kinds, tags, modifiedAfterMs, modifiedBeforeMs } = filters;
  const time = new Date(modified).getTime();
  const own = TAGGED[nameOf(path)] ?? [];
  return (
    (within === null || path.startsWith(`${within.replace(/\\$/, "")}\\`)) &&
    (kinds.length === 0 || kinds.includes(kind)) &&
    (tags.length === 0 || tags.some((tag) => own.includes(tag))) &&
    time >= (modifiedAfterMs ?? 0) &&
    time <= (modifiedBeforeMs ?? Number.POSITIVE_INFINITY)
  );
}

function find(text: string, filters: SearchFilters): SearchHit[] {
  const found = files.filter((each) => meets(each, filters));
  // Without words, the newest come first.
  if (!text.trim()) found.sort((a, b) => b.modified.localeCompare(a.modified));
  return found.flatMap(({ path, kind, size, modified }) => {
    const name = nameOf(path);
    const all = { method: "exact" as const, highlights: [] };
    const match = text.trim() ? sampleMatch(name, text) : all;
    const modifiedMs = new Date(modified).getTime();
    return match ? [{ path, name, kind, size, modifiedMs, ...match, excerpt: null }] : [];
  });
}

function findInside(text: string, filters: SearchFilters): SearchHit[] {
  const wanted = text.trim().toLowerCase();
  return files.flatMap((each) => {
    const { path, kind, size, modified } = each;
    const [page, passage] = PASSAGES[nameOf(path)] ?? [];
    if (!passage?.toLowerCase().includes(wanted) || !meets(each, filters)) return [];
    const highlights = [
      ...passage.matchAll(new RegExp(wanted.replace(/[^\p{L}\p{N}]/gu, "\\$&"), "gi")),
    ].map(({ index }) => ({ start: index, end: index + wanted.length }));
    const common = { path, name: nameOf(path), kind, size, highlights: [] };
    const modifiedMs = new Date(modified).getTime();
    const excerpt = { text: passage, highlights, page: page ?? null };
    return [{ ...common, modifiedMs, method: "content", excerpt }];
  });
}

const location = (path: string, state: IndexState, more = {}): IndexedLocation => ({
  path,
  enabled: true,
  state,
  items: 48_216,
  progress: null,
  updatedMs: now().getTime(),
  checkMinutes: null,
  partOf: null,
  ...more,
});

const DRIVE: Record<string, IndexedLocation> = {
  "index-building": location("D:\\", "building", { progress: 0.4 }),
  "index-rebuilding": location("D:\\", "rebuilding", { progress: 0.629 }),
  "index-failed": location("D:\\", "failed"),
};

/** The network location is not indexed. */
let index: IndexStatus = {
  locations: [
    location("C:\\", "ready"),
    DRIVE[startParams.state ?? ""] ?? location("D:\\", "ready"),
  ],
  excluded: [],
  pendingContents: 0,
  paused: startParams.state === "index-paused",
  diskBytes: 180 * MB,
};

function setIndex(change: Partial<IndexStatus>, host: MockHost) {
  index = { ...index, ...change };
  host.emit("search.indexStatusChanged", index);
}

/** Indexes everything that is not ready, which takes a moment. */
function build(locations: IndexedLocation[], host: MockHost): Record<string, never> {
  setIndex({ locations }, host);
  setTimeout(() => {
    const ready = index.locations.map((each) => ({ ...each, state: "ready" as const }));
    setIndex({ locations: ready }, host);
  }, 1200);
  return {};
}

/** Conditions that nobody understands, such as `date:soon`. */
const ignoredIn = (text: string) => text.match(/\p{L}+[:：]\S*/gu) ?? [];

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
  { path: "D:\\工作\\秋季画册项目\\项目计划书.docx", folder: false, kind: "document" },
  { path: "D:\\工作\\秋季画册项目\\印刷预算.xlsx", folder: false, kind: "spreadsheet" },
  { path: "D:\\工作\\秋季画册项目\\样片", folder: true, kind: "folder" },
] as const;
let failures = startParams.state === "search-fails" ? 1 : 0;

/**
 * States, given as `state` in the address: `search-fails` (works on the second try),
 * `search-slow` (each answer takes a second), `no-history`,
 * `nothing-yet` (neither history nor recent files), `preview-slow`, `index-building`,
 * `index-paused`, `index-rebuilding`, `index-failed`, `skipped` (folders outside the index),
 * `match-slow` (commands and settings are found after 200 ms).
 */
export default {
  "search.query": async ({ id, text: typed, scope, filters, offset, limit }, host) => {
    if (failures-- > 0) throw new HostError({ code: "internal" });
    if (startParams.state === "search-slow") await pause(1000);
    const ignored = ignoredIn(typed);
    const text = ignored.reduce((rest, condition) => rest.replace(condition, ""), typed).trim();
    const hits = scope === "contents" ? findInside(text, filters) : find(text, filters);
    const results: SearchResults = {
      id,
      hits: hits.slice(offset, offset + limit),
      total: hits.length,
      elapsedMs: 2,
      more: false,
      incomplete: index.locations.some(({ state }) => state === "building"),
      reading: null,
      skipped: 0,
      ignored,
      error: null,
    };
    const { within } = filters;
    if (!within || index.locations.some(({ path }) => within.startsWith(path))) return results;
    // Outside the index, the first ones come at once and the others a moment later.
    setTimeout(() => {
      const skipped = startParams.state === "skipped" ? 3 : 0;
      host.emit("search.resultsChanged", { ...results, skipped });
    }, 800);
    const reading = { items: 1200, folder: within };
    return { ...results, hits: results.hits.slice(0, 1), total: 1, more: true, reading };
  },
  "search.cancel": () => ({}),
  "search.indexStatus": () => index,
  "search.pauseIndexing": ({ paused }, host) => {
    setIndex({ paused }, host);
    return {};
  },
  "search.rebuild": ({ paths }, host) =>
    build(
      index.locations.map((each) =>
        paths.length === 0 || paths.includes(each.path)
          ? { ...each, state: "rebuilding", progress: 0.629 }
          : each,
      ),
      host,
    ),
  "search.setLocations": ({ locations }, host) =>
    build(
      locations.map(
        ({ path, enabled }) =>
          index.locations.find((each) => each.path === path) ??
          location(path, "building", { enabled }),
      ),
      host,
    ),
  "search.matchTexts": async ({ text, candidates }) => {
    if (startParams.state === "match-slow") await pause(200);
    return {
      matches: candidates.flatMap((name, candidate) => {
        const match = sampleMatch(name, text);
        return match ? [{ candidate, ...match }] : [];
      }),
    };
  },
  "library.tags": () => ({ tags: [...tags] }),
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
    const openedMs = now().getTime();
    return {
      items: items.slice(0, limit).map((item) => ({ ...item, openedMs })),
      total: items.length,
    };
  },
  "library.recordOpened": () => ({}),
  "shell.pick": () => ({ path: "D:\\图片\\2026" }),
  "shell.open": ({ items: [item] }) => {
    if (item?.kind === "path" && item.path.startsWith("\\\\")) {
      throw new HostError({ code: "notFound", path: item.path });
    }
    return {};
  },
  "media.visuals": ({ items }) => ({
    items: items.map((item) => {
      const { picture } = fileAt(item) ?? {};
      const url = picture ? pictureNamed(picture) : null;
      return { url, width: 600, height: 400, durationMs: null, approximate: false };
    }),
  }),
  "media.release": () => ({}),
  "media.preview": async ({ item }) => {
    if (startParams.state === "preview-slow") await pause(600);
    return { version: "1", preview: previewOf(fileAt(item)) };
  },
  "media.cancelPreview": () => ({}),
  "browse.measure": async ({ measure }) => {
    if (startParams.state === "preview-slow") await pause(600);
    const sums = { files: 21, folders: 3, bytes: 380 * MB, diskBytes: 380 * MB, unreadable: 0 };
    return { measure, ...sums };
  },
  "browse.stopMeasure": () => ({}),
} satisfies MockHandlers;
