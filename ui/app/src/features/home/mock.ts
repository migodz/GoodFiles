import type { FileKind, RecentItem, VisualInfo } from "@goodfiles/contracts";
import { HostError } from "../../core/bridge";
import type { MockHandlers, MockHost } from "../../core/mock";
import { now, startParams } from "../../core/params";
import { isInside, pathKey } from "./paths";

const { state, rows } = startParams;
const PROJECT = "D:\\工作\\秋季画册项目";
const DOWNLOADS = "D:\\下载";
const REFERENCES = "D:\\工作\\参考资料";
const PHOTOS = `${PROJECT}\\样片`;
const EXCLUDED = "D:\\工作\\合同与报价";

const photographs = import.meta.glob<string>("../../../../../docs/design/assets/samples/*.jpg", {
  query: "?url",
  import: "default",
  eager: true,
});
const photograph = (name: string): VisualInfo => ({
  url: Object.entries(photographs).find(([path]) => path.endsWith(`/${name}.jpg`))?.[1] ?? null,
  width: 600,
  height: 400,
  durationMs: null,
  approximate: false,
});

/** What is added to the address is not part of the picture. */
const drawing = (width: number, height: number, content: string): VisualInfo => ({
  url: `data:image/svg+xml,${encodeURIComponent(
    `<svg xmlns="http://www.w3.org/2000/svg" width="${width * 2}" height="${height * 2}" viewBox="0 0 ${width} ${height}" font-family="sans-serif" fill="#2A2825"><rect width="${width}" height="${height}" fill="#fff"/>${content}</svg>`,
  )}#`,
  width,
  height,
  durationMs: null,
  approximate: false,
});

function pageOf(title: string, lines: readonly string[]): VisualInfo {
  const texts = lines.map((line, index) => {
    const heading = /^[一二三]、/.test(line);
    return `<text x="28" y="${78 + index * 20}" font-size="${heading ? 12 : 10}" font-weight="${heading ? 600 : 400}">${line}</text>`;
  });
  const top = `<text x="28" y="48" font-size="18" font-weight="700">${title}</text>`;
  return drawing(268, 379, top + texts.join(""));
}

const plan = pageOf("秋季画册项目计划书", [
  "版本 1.4　2026 年 12 月 30 日",
  "一、项目目标",
  "完成画册《山与水》的拍摄、编辑、设计与",
  "印刷。全书 48 页，收录秋季风光作品 40 幅。",
  "二、进度安排",
  "10 月 18 日至 22 日　　外景拍摄",
  "11 月　　图片筛选与调色",
]);
const minutes = pageOf("会议纪要", ["2026 年 12 月 30 日", "一、封面方案", "二、印刷排期"]);

const budget = drawing(
  196,
  122,
  [
    ["项目", "数量", "金额"],
    ["内页印刷", "2,000", "38,400"],
    ["封面印刷", "2,000", "9,600"],
    ["装订", "2,000", "12,000"],
    ["打样", "3", "1,800"],
    ["合计", "", "61,800"],
  ]
    .map((cells, row) => {
      const y = 14 + row * 20;
      const [name, count, sum] = cells.map(
        (cell, column) =>
          `<text x="${[6, 118, 190][column]}" y="${y}" font-size="7" text-anchor="${column > 0 ? "end" : "start"}">${cell}</text>`,
      );
      return `${name}${count}${sum}<path d="M0 ${y + 6}H196" stroke="#DDD9D3" stroke-width=".5"/>`;
    })
    .join(""),
);

interface Sample {
  path: string;
  kind: FileKind;
  opened: string;
  visual?: VisualInfo;
  missing?: boolean;
}

/** The newest first. */
const files: readonly Sample[] = [
  { path: `${PROJECT}\\项目计划书.docx`, kind: "document", opened: "12-30T10:42", visual: plan },
  {
    path: `${DOWNLOADS}\\微信图片_20261230.jpg`,
    kind: "image",
    opened: "12-30T09:47",
    visual: photograph("bird"),
  },
  {
    path: `${DOWNLOADS}\\会议纪要_1230.docx`,
    kind: "document",
    opened: "12-30T09:12",
    visual: minutes,
  },
  {
    path: `${PROJECT}\\版式设计\\章节页_林海.psd`,
    kind: "design",
    opened: "12-29T17:20",
    visual: photograph("lake"),
  },
  {
    path: `${PROJECT}\\印刷预算.xlsx`,
    kind: "spreadsheet",
    opened: "12-29T11:08",
    visual: budget,
  },
  { path: `${PROJECT}\\封面草图_02.png`, kind: "image", opened: "12-29T10:26", missing: true },
  {
    path: `${PROJECT}\\画册版式 V3.pdf`,
    kind: "pdf",
    opened: "12-28T18:30",
    visual: photograph("fjord"),
  },
  {
    path: `${PROJECT}\\封面设计.psd`,
    kind: "design",
    opened: "12-28T15:12",
    visual: photograph("mist"),
  },
  { path: `${DOWNLOADS}\\纸张报价单.xlsx`, kind: "spreadsheet", opened: "12-28T14:05" },
  {
    path: "\\\\nas\\studio\\花絮\\花絮剪辑.mp4",
    kind: "video",
    opened: "12-24T16:40",
    visual: { ...photograph("windmill"), durationMs: 96_000 },
  },
  { path: `${PROJECT}\\拍摄脚本.md`, kind: "text", opened: "12-23T10:15" },
  { path: `${PROJECT}\\图片清单.json`, kind: "code", opened: "12-22T19:02" },
  {
    path: `${REFERENCES}\\Brand Guidelines for Printed Matter and Digital Publications 2026 Final.pptx`,
    kind: "presentation",
    opened: "12-18T09:30",
    visual: photograph("field"),
  },
  ...Array.from({ length: 25 }, (_, index) => ({
    path: `${PHOTOS}\\山谷 ${String(index + 1).padStart(2, "0")}.jpg`,
    kind: "image" as const,
    opened: `12-${String(17 - Math.floor(index / 2)).padStart(2, "0")}T0${9 - (index % 2)}:20`,
    visual: photograph(["valley", "peak", "sunset", "tree"][index % 4] ?? "valley"),
  })),
];

/** With `rows` in the address, as many files as that. */
const many = (): RecentItem[] =>
  Array.from({ length: rows }, (_, index) => ({
    path: `${PHOTOS}\\连拍 ${String(index + 1).padStart(5, "0")}.jpg`,
    folder: false,
    kind: "image",
    openedMs: now().getTime() - index * 600_000,
  }));

const folder = (path: string, opened: string): RecentItem => ({
  path,
  folder: true,
  kind: "folder",
  openedMs: new Date(`2026-${opened}`).getTime(),
});

const contents: Readonly<Record<string, readonly [items: number, samples: readonly Sample[]]>> = {
  [PROJECT]: [14, files.filter(({ path }) => /画册版式|计划书|封面设计/.test(path))],
  [PHOTOS]: [86, files.filter(({ path }) => /山谷 0[123]/.test(path))],
  [DOWNLOADS]: [16, files.filter(({ path }) => /微信图片|会议纪要/.test(path))],
  [REFERENCES]: [42, files.filter(({ path }) => /Brand/.test(path))],
  "D:\\工作\\春季画册项目": [58, files.filter(({ path }) => /山谷 0[56]|计划书/.test(path))],
  "D:\\工作\\品牌规范": [9, []],
};

const empty = state === "nothing-yet";
let recent: RecentItem[] = empty
  ? []
  : [
      ...(rows > 0
        ? many()
        : files.map(({ path, kind, opened }) => ({
            path,
            folder: false,
            kind,
            openedMs: new Date(`2026-${opened}`).getTime(),
          }))),
      folder(PROJECT, "12-30T10:40"),
      folder(PHOTOS, "12-30T09:50"),
      folder(DOWNLOADS, "12-29T14:00"),
      folder(REFERENCES, "12-28T11:30"),
      folder("D:\\工作\\春季画册项目", "12-21T11:30"),
    ];
let frequent = empty
  ? []
  : [DOWNLOADS, PROJECT, EXCLUDED, "D:\\工作\\春季画册项目", "D:\\工作\\品牌规范", "D:\\图片"];
let hidden: readonly string[] = [];
const forgotten = new Map<string, { items: RecentItem[]; folders: string[] }>();
let removals = 0;
let failures = state === "recent-fails" ? 1 : 0;
let off = state === "recent-off";

function changed(host: MockHost): void {
  const none = { tags: false, favorites: false, searches: false, paths: [], more: false };
  host.emit("library.changed", { ...none, recent: true });
}

const slowly = () =>
  new Promise((resolve) => {
    if (state !== "library-loading") setTimeout(resolve, state === "library-slow" ? 1500 : 0);
  });
const isNewest = (a: RecentItem, b: RecentItem) => b.openedMs - a.openedMs;
const sampleOf = (path: string) => files.find((file) => file.path === path);

/**
 * States, given as `state` in the address: `nothing-yet`, `recent-off`, `recent-fails` (works on
 * the second try), `library-missing` (a host that has none of this yet), `library-slow`,
 * `library-loading` (no answer at all), `folders-away` (one folder is locked, another out of
 * reach).
 * What other features ask for is left to their own samples.
 */
const handlers = {
  "library.recent": async ({ limit, folders }) => {
    if (folders === undefined) return undefined;
    await slowly();
    if (failures > 0 && !folders) {
      failures -= 1;
      throw new HostError({ code: "internal" });
    }
    const items = off ? [] : recent.filter((item) => item.folder === folders).toSorted(isNewest);
    return { items: items.slice(0, limit), total: items.length };
  },
  "library.frequent": async ({ limit }) => {
    await slowly();
    const items = off ? [] : frequent.map((path) => folder(path, "12-30T10:00"));
    return { items: items.slice(0, limit), total: items.length };
  },
  "library.favorites": async () => {
    await slowly();
    const paths = empty ? [] : [PROJECT, PHOTOS, REFERENCES];
    return { items: paths.map((path) => ({ path, folder: true })) };
  },
  "library.hiddenFolders": () => ({ paths: [...hidden] }),
  "library.setHiddenFolders": ({ paths }, host) => {
    hidden = paths;
    changed(host);
    return {};
  },
  "library.recordOpened": ({ paths }, host) => {
    const isRecorded = (path: string) => paths.some((each) => pathKey(each) === pathKey(path));
    const known = recent.filter(({ path }) => isRecorded(path));
    recent = [
      ...known.map((item) => ({ ...item, openedMs: now().getTime() })),
      ...recent.filter(({ path }) => !isRecorded(path)),
    ];
    changed(host);
    return {};
  },
  "library.forgetRecent": ({ paths }, host) => {
    const gone = recent.filter(({ path }) => paths.includes(path));
    recent = recent.filter(({ path }) => !paths.includes(path));
    const folders = frequent.filter((path) => paths.includes(path));
    frequent = frequent.filter((path) => !paths.includes(path));
    const id = gone.length > 0 || folders.length > 0 ? String(++removals) : null;
    if (id) forgotten.set(id, { items: gone, folders });
    changed(host);
    return { forgotten: id };
  },
  "library.restoreRecent": ({ forgotten: id }, host) => {
    const gone = forgotten.get(id);
    if (!gone) throw new HostError({ code: "notFound" });
    forgotten.delete(id);
    recent = [...recent, ...gone.items];
    frequent = [...frequent, ...gone.folders];
    changed(host);
    return {};
  },
  "library.clearRecent": ({ sinceMs = 0 }, host) => {
    recent = recent.filter(({ openedMs }) => openedMs < sinceMs);
    if (sinceMs === 0) frequent = [];
    forgotten.clear();
    changed(host);
    return {};
  },
  // Stored by the samples of the settings. Every window is told about it, also this one.
  "settings.set": ({ values }, host) => {
    if ("settings.keepRecent" in values) {
      off = values["settings.keepRecent"] === false;
      host.emit("settings.changed", { values, reset: [] });
    }
    return undefined;
  },
  "settings.get": () => (off ? { values: { "settings.keepRecent": false } } : undefined),
  "search.indexStatus": () => ({
    locations: [],
    excluded: [EXCLUDED],
    pendingContents: 0,
    paused: false,
    diskBytes: 0,
  }),
  "browse.itemDetails": ({ paths }) => ({
    items: paths.map((path) => ({
      path,
      state: sampleOf(path)?.missing
        ? ("missing" as const)
        : isInside(path, ["\\\\nas\\studio"])
          ? ("offline" as const)
          : ("present" as const),
      kind: sampleOf(path)?.kind ?? "other",
      size: null,
      modifiedMs: null,
    })),
  }),
  "browse.folderSummary": ({ path }) => {
    if (state === "folders-away" && path === PHOTOS) throw new HostError({ code: "accessDenied" });
    if (state === "folders-away" && path === REFERENCES) throw new HostError({ code: "offline" });
    const [items, samples] = contents[path] ?? [0, []];
    return { path, items, samples: samples.map((sample) => sample.path) };
  },
  "media.visuals": ({ items }) => {
    const known = items.map((item) => (item.kind === "path" ? sampleOf(item.path) : undefined));
    if (known.some((sample) => !sample) && rows === 0) return undefined;
    const none = { url: null, width: 0, height: 0, durationMs: null, approximate: false };
    return { items: known.map((sample) => sample?.visual ?? none) };
  },
  "shell.open": ({ items: [item] }) => {
    if (item?.kind !== "path" || !sampleOf(item.path)?.missing) return undefined;
    throw new HostError({ code: "notFound", path: item.path });
  },
} satisfies MockHandlers;

const isPart = (name: string) => /^(library|browse|media)\./.test(name);
const missing = () => {
  throw new HostError({ code: "unavailable" });
};

export default (state === "library-missing"
  ? Object.fromEntries(
      Object.keys(handlers)
        .filter(isPart)
        .map((name) => [name, missing]),
    )
  : handlers) satisfies MockHandlers;
