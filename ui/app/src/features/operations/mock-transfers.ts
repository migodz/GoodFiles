// The transfers of the design, with the numbers that it shows.
import type {
  Conflict,
  JournalEntry,
  OperationKind,
  OperationStatus,
  OperationSummary,
  SpeedPoint,
} from "@goodfiles/contracts";
import { now } from "../../core/params";
import { samplePictures } from "./mock-pictures";
import { sampleFailures, sampleStatus } from "./sample";

const MB = 1024 ** 2;
const GB = 1024 ** 3;
const DAY = 86_400_000;

const WORK = "D:\\工作";
const ALBUM = `${WORK}\\秋季画册项目`;
const BACKUP = "\\\\nas\\studio\\画册备份";

const about = (
  kind: OperationKind,
  sample: string,
  source: string,
  target: string,
): OperationSummary => ({
  kind,
  origin: { kind: "user" },
  sample,
  source,
  target,
  chosenItems: 1,
  sampleKind: sample.endsWith(".pdf") ? "pdf" : sample.endsWith(".zip") ? "archive" : "folder",
});

const main = sampleStatus({
  task: 1,
  operation: about("copy", "花絮原片", WORK, BACKUP),
  doneItems: 26,
  totalItems: 42,
  doneBytes: 115.4 * GB,
  totalBytes: 186 * GB,
  bytesPerSecond: 112 * MB,
  remainingMs: (11 * 60 - 20) * 1000,
  current: `${WORK}\\花絮原片\\C0027.mp4`,
});

const second = sampleStatus({
  task: 2,
  operation: about("extract", "活动照片.zip", "D:\\下载", `${WORK}\\展览`),
  doneItems: 80,
  totalItems: 236,
  doneBytes: 0.86 * GB,
  totalBytes: 2.5 * GB,
  bytesPerSecond: 186 * MB,
  remainingMs: 8_600,
});

const facts = (path: string, modifiedMs: number, size: number) => ({
  path,
  kind: "image" as const,
  size,
  modifiedMs,
});

const undecided = sampleStatus({
  task: 3,
  operation: about("copy", "样片", ALBUM, BACKUP),
  state: "needsDecision",
  doneItems: 83,
  totalItems: 86,
  doneBytes: 1.1 * GB,
  totalBytes: 1.2 * GB,
  openConflicts: 3,
  conflicts: [1, 2, 3].map((id) => ({
    id,
    incoming: facts(
      `${ALBUM}\\样片\\2026-10-22_湖畔_0${id}.jpg`,
      now().getTime() - 2 * DAY,
      8.6 * MB,
    ),
    existing: facts(
      `${BACKUP}\\样片\\2026-10-22_湖畔_0${id}.jpg`,
      now().getTime() - 9 * DAY,
      8.4 * MB,
    ),
    identical: false,
    replacedIsKept: true,
    keepBothName: `2026-10-22_湖畔_0${id} (2).jpg`,
  })),
});

samplePictures.push(
  ["2026-10-19_公路", "road", 4672, 7008],
  ["2026-10-20_林间", "beam", 7008, 4672],
  ["2026-10-21_雪山", "peak", 7008, 4672],
  ["2026-10-22_湖畔", "lake", 7008, 4672],
);

/**
 * Of what is copied or moved in the states `conflict` (as in the design), `conflict-comparing`,
 * `conflict-folder`, `conflict-for-good` (nothing can be recycled there) and `conflicts`, in which other operations have them as well.
 */
export function sampleConflicts(state: string | null): Conflict[] {
  if (!state?.startsWith("conflict")) return [];
  const isFolder = state === "conflict-folder";
  const names = isFolder
    ? ["版式设计"]
    : ["2026-10-19_公路_01.jpg", "2026-10-20_林间_01.jpg", "2026-10-21_雪山_01.jpg"];
  return names.map((name, i) => {
    const dot = isFolder ? name.length : name.lastIndexOf(".");
    const own = { kind: isFolder ? ("folder" as const) : ("image" as const) };
    const same = state === "conflict-comparing";
    return {
      id: i + 1,
      incoming: {
        ...own,
        path: `${ALBUM}\\样片\\${name}`,
        modifiedMs: new Date(2026, 11, 27, 21, 6).getTime(),
        size: isFolder ? null : 10.6 * MB,
      },
      existing: {
        kind: state.startsWith("conflicts-mixed") ? ("folder" as const) : own.kind,
        path: `${BACKUP}\\${name}`,
        modifiedMs: new Date(2026, 10, 3, 19, 40).getTime(),
        size: isFolder ? null : (same ? 10.6 : 9.8) * MB,
      },
      identical: null,
      // The last one alone in the states `conflicts-for-good-late` and `-slow`.
      replacedIsKept: /-for-good-/.test(state) ? i < 2 : !state.endsWith("-for-good"),
      keepBothName: `${name.slice(0, dot)} (2)${name.slice(dot)}`,
    };
  });
}

const failed = sampleStatus({
  task: 4,
  operation: about("copy", "合同与报价", ALBUM, BACKUP),
  ...sampleFailures(
    ["accessDenied", `${ALBUM}\\合同与报价\\合同.docx`],
    ["inUse", `${ALBUM}\\合同与报价\\报价单.xlsx`],
    ["pathTooLong", `${ALBUM}\\合同与报价\\补充协议与往来确认函.docx`],
    ["verificationFailed", `${ALBUM}\\合同与报价\\附件.pdf`],
  ),
  doneItems: 3,
  totalItems: 7,
  doneBytes: 38 * MB,
  totalBytes: 42 * MB,
});

const still = { bytesPerSecond: 0, remainingMs: null, current: null };
const nothingYet = { ...still, doneItems: 0, totalItems: 0, doneBytes: 0, totalBytes: 0 };

/**
 * States of the page: `empty`, `preparing` (with one that waits), `paused`, `interrupted` (for
 * each reason that is not up to the user), `failed` (each kind of problem), `ended` (nothing
 * goes on). Otherwise as in the design.
 */
export function sampleTransfers(state: string | null): OperationStatus[] {
  switch (state) {
    case "empty":
    case "ended":
      return [];
    case "preparing":
      return [
        { ...main, ...nothingYet, state: "preparing" },
        { ...second, ...nothingYet, state: "queued" },
      ];
    case "paused":
      return [{ ...main, ...still, state: "paused", paused: { kind: "user" } }, second];
    case "interrupted":
      return [
        {
          ...main,
          ...still,
          state: "paused",
          paused: { kind: "connectionLost", path: "\\\\nas\\studio" },
        },
        {
          ...second,
          ...still,
          state: "paused",
          hasChanges: false,
          paused: { kind: "diskFull", path: "D:\\", missingBytes: 1.6 * GB },
        },
      ];
    case "failed":
      return [main, failed];
    case "conflict":
    case "conflict-comparing":
    case "conflict-for-good":
    case "conflict-folder": {
      const conflicts = sampleConflicts(state);
      return [main, second, { ...undecided, conflicts, openConflicts: conflicts.length }];
    }
    default:
      return [main, second, undecided];
  }
}

const record = (
  id: string,
  operation: OperationSummary,
  daysAgo: number,
  bytes: number,
  change: Partial<JournalEntry> = {},
): JournalEntry => {
  const date = new Date(now().getTime() - daysAgo * DAY);
  if (daysAgo === 1) date.setHours(17, 32);
  else date.setHours(10, 20);
  return {
    id,
    atMs: date.getTime(),
    operation,
    items: 1,
    undone: false,
    canUndo: true,
    state: "done",
    verified: false,
    bytes,
    skippedItems: 0,
    ...change,
  };
};

export function sampleRecords(state: string | null): JournalEntry[] {
  if (state === "empty") return [];
  const [move, copy, compress] = [
    about("move", "画册版式 V2.pdf", ALBUM, `${ALBUM}\\归档`),
    about("copy", "版式设计", ALBUM, BACKUP),
    about("compress", "印刷素材", ALBUM, `${ALBUM}\\印刷素材.zip`),
  ];
  const other = state === "ended";
  return [
    record("3", move, 0, 23.9 * MB),
    record("2", copy, 1, 1.3 * GB, other ? { verified: true } : {}),
    record("1", compress, 8, 1.1 * GB),
    ...(other
      ? [
          record("0", second.operation, 9, 0.4 * GB, { state: "cancelled" }),
          record("-1", failed.operation, 400, 38 * MB, { state: "partial" }),
        ]
      : []),
  ];
}

/** Heights of the curve in the design, in percent. */
const SPEEDS = [
  6, 24, 42, 55, 68, 74, 84, 88, 90, 86, 72, 62, 50, 48, 52, 58, 66, 62, 58, 58, 38, 44, 51, 54, 90,
  83, 71, 76, 80, 80, 73, 65, 47, 49, 50, 55, 62, 73, 67, 68, 69, 74, 84, 94, 93, 85,
];

/** The course of the main transfer up to now. */
export function speedsBefore({ task, doneBytes }: OperationStatus): SpeedPoint[] {
  if (task !== main.task) return [];
  return SPEEDS.map((speed, i) => ({
    doneBytes: (doneBytes * i) / (SPEEDS.length - 1),
    bytesPerSecond: (112 * MB * speed) / 85,
  }));
}

export const sampleRecord = (id: string, operation: OperationSummary): JournalEntry =>
  record(id, operation, 0, 0);
