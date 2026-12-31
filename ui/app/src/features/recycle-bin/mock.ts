import type { FileKind, RecycledItem, RecycledQuery } from "@goodfiles/contracts";
import { HostError } from "../../core/bridge";
import type { MockHandlers } from "../../core/mock";
import { now, startParams } from "../../core/params";
import { moment } from "../operations/attention";
import { effects } from "../operations/mock";
import { samplePictures } from "../operations/mock-pictures";
import { emptyBin } from "./purge";
import { useBin } from "./state";

const KB = 1024;
const MB = 1024 * KB;
const GB = 1024 * MB;

/** Name, folder, kind, days ago, time, size, and what is special about it. */
type Sample = [string, string, FileKind, number, string, number, ("missing" | "taken")?];
const ALBUM = "D:\\工作\\秋季画册项目";
const SAMPLES: Sample[] = [
  ["画册版式 V1.pdf", ALBUM, "pdf", 0, "10:31", 21.2 * MB],
  ["旧版样张", "D:\\工作\\归档", "folder", 0, "09:58", 186 * MB],
  ["IMG_4029.jpg", `${ALBUM}\\样片`, "image", 1, "16:20", 12.1 * MB],
  ["IMG_4030.jpg", `${ALBUM}\\样片`, "image", 1, "16:20", 11.7 * MB],
  ["合同草稿.docx", "D:\\工作\\合同", "document", 1, "11:36", 54 * KB, "taken"],
  ["海报_旧版.psd", "D:\\工作\\春季展览", "design", 3, "15:18", 204 * MB, "missing"],
  ["字体备份.zip", "C:\\下载", "archive", 5, "14:02", 612 * MB],
  ["试拍_0918.mp4", "D:\\工作\\花絮原片", "video", 9, "17:45", 1.8 * GB],
  ["费用汇总_旧.xlsx", "D:\\工作", "spreadsheet", 11, "09:12", 71 * KB],
  ["录音_1203.m4a", "C:\\下载", "audio", 14, "18:30", 18.4 * MB],
  ["展览场地平面图_旧.pdf", "C:\\下载", "pdf", 16, "10:05", 14.8 * MB],
  ["IMG_3987.jpg", `${ALBUM}\\样片`, "image", 18, "13:22", 10.9 * MB],
  ["素材备份_11 月.zip", "D:\\工作\\归档", "archive", 21, "19:40", 1.2 * GB],
  ["拍摄笔记.md", "D:\\工作", "text", 24, "08:55", 9 * KB],
  ["安装程序.exe", "C:\\下载", "application", 26, "12:00", 402 * MB],
  ["未命名.png", "C:\\下载", "image", 27, "15:30", 3.1 * MB],
  ["会议记录_1101.docx", "C:\\下载", "document", 29, "10:10", 88 * KB],
  ["排版参考.epub", "C:\\下载", "document", 30, "20:15", 42 * MB],
  ["样张说明.txt", "D:\\工作\\归档", "text", 33, "11:11", 2 * KB],
  ["封面方案 A.ai", "D:\\工作\\归档", "design", 35, "16:16", 4 * MB],
  ["封面方案 B.ai", "D:\\工作\\归档", "design", 35, "16:16", 3 * MB],
  ["供应商名单.csv", "D:\\工作", "spreadsheet", 40, "09:30", 6 * KB],
  ["旧字体", "C:\\下载", "folder", 44, "14:14", 96 * MB],
];

samplePictures.push(
  ["IMG_4029", "lake", 6000, 4000],
  ["IMG_4030", "sunset", 6000, 4000],
  ["IMG_3987", "peak", 6000, 4000],
  ["海报_旧版", "ridge", 3508, 4961],
  ["试拍_0918", "tree", 3840, 2160],
  ["未命名.png", "sea", 1920, 1280],
);

const state = startParams.state ?? "";
const at = (daysAgo: number, time: string) => {
  const date = new Date(now());
  const [hours = 0, minutes = 0] = time.split(":").map(Number);
  date.setDate(date.getDate() - daysAgo);
  return date.setHours(hours, minutes, 0, 0);
};

const itemOf = (sample: Sample, row: number): RecycledItem => {
  const [name, folder, kind, daysAgo, time, size, special] = sample;
  return {
    id: `${folder.slice(0, 3)}$Recycle.Bin\\S-1-5-21\\${row}\\${name}`,
    name,
    originalPath: `${folder}\\${name}`,
    kind,
    size: Math.round(size),
    deletedMs: at(daysAgo, time),
    originalFolderExists: special !== "missing",
    nameTaken: special === "taken",
  };
};

const count = startParams.rows || SAMPLES.length;
let items: RecycledItem[] =
  state === "empty"
    ? []
    : Array.from({ length: count }, (_, row) =>
        itemOf(SAMPLES[row % SAMPLES.length] as Sample, row),
      );
const LIMITS: Record<string, number> = { "C:\\": 25 * GB, "D:\\": 90 * GB };
if (state === "full") LIMITS["D:\\"] = 3.6 * GB;

const driveOf = ({ id }: RecycledItem) => id.slice(0, 3);
// Only the bin that is switched off still contains something.
if (state === "off") items = items.filter((item) => driveOf(item) === "D:\\");
const total = (all: readonly RecycledItem[]) => all.reduce((sum, { size }) => sum + (size ?? 0), 0);

function find(query: RecycledQuery): RecycledItem[] {
  const { scope, sort, descending } = query;
  const by = {
    name: (item: RecycledItem) => item.name,
    originalPath: (item: RecycledItem) => item.originalPath,
    deleted: (item: RecycledItem) => item.deletedMs,
    kind: (item: RecycledItem) => item.kind,
    size: (item: RecycledItem) => item.size ?? 0,
  }[sort];
  const compare = new Intl.Collator("zh-CN", { numeric: true }).compare;
  return items
    .filter((item) => scope.kind === "all" || driveOf(item) === scope.drive)
    .sort((a, b) => {
      const [x, y] = [by(a), by(b)];
      const order = typeof x === "number" ? x - Number(y) : compare(x, String(y));
      return descending ? -order : order;
    });
}

effects.push((operation, host) => {
  const { kind } = operation;
  const some = kind === "restore" || kind === "purge";
  if (!some && kind !== "restoreAll" && kind !== "emptyRecycleBin") return undefined;
  const gone = items.filter((item) =>
    some
      ? operation.items.includes(item.id)
      : operation.scope.kind === "all" || operation.scope.drive === driveOf(item),
  );
  items = items.filter((item) => !gone.includes(item));
  host.emit("ops.recycleBinChanged", { drives: [...new Set(gone.map(driveOf))] });
  const back = kind === "restore" || kind === "restoreAll";
  const target = kind === "restore" ? operation.target : null;
  const restored = gone.map(({ name, originalPath, deletedMs }) => ({
    from: originalPath,
    to: target === null ? originalPath : `${target}\\${name}`,
    deletedMs,
  }));
  return { restored: back ? restored : [] };
});

// What the pictures of the design have selected.
const CHOSEN: Record<string, string[]> = {
  "": ["海报_旧版.psd"],
  selection: ["IMG_4029.jpg", "IMG_4030.jpg", "合同草稿.docx"],
};
const chosen = CHOSEN[state];
if (startParams.place?.kind === "recycleBin" && chosen) {
  const stop = useBin.subscribe(({ complete, items: shown }) => {
    if (!complete) return;
    stop();
    const ids = shown.filter(({ name }) => chosen.includes(name)).map(({ id }) => id);
    useBin.setState({ selection: new Set(ids.slice(0, chosen.length)) });
  });
}

if (state === "emptying") {
  const stop = useBin.subscribe(({ bins }) => {
    if (!bins) return;
    stop();
    setTimeout(() => emptyBin({ drive: null, since: moment() }));
  });
}

let hasFailed = false;
const binsNow = () =>
  ["C:\\", "D:\\"]
    .filter((_, i) => state !== "one" || i === 0)
    .map((drive) => {
      const own = items.filter((item) => driveOf(item) === drive);
      const capacity = LIMITS[drive] ?? null;
      const enabled = state !== "off" || drive === "C:\\";
      return { drive, enabled, items: own.length, bytes: total(own), capacity };
    });

export default {
  /** Fails once in the state `bins-failed`. */
  "ops.recycleBins": () => {
    if (state === "bins-failed" && !hasFailed) {
      hasFailed = true;
      throw new HostError({ code: "internal" });
    }
    return { bins: binsNow() };
  },
  "ops.recycled": async (query) => {
    // The drive D: answers late, or not at all. `failed` is for all of them.
    const isLast = query.scope.kind === "drive" && query.scope.drive === "D:\\";
    if (state === "slow-drive" && isLast) await new Promise((done) => setTimeout(done, 1500));
    if (state === "failed" || (state === "failed-drive" && isLast)) {
      throw new HostError({ code: "offline" });
    }
    const found = find(query);
    const from = query.after === null ? 0 : Number(query.after);
    const to = from + query.limit;
    const kinds = Map.groupBy(found, ({ kind }) => kind);
    return {
      items: found.slice(from, to),
      next: to < found.length ? String(to) : null,
      totalItems: found.length,
      totalBytes: total(found),
      kinds: [...kinds].map(([kind, all]) => ({ kind, items: all.length })),
    };
  },
} satisfies MockHandlers;
