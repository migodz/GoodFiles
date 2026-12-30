// The transfers of the design, with the numbers that it shows.
import type { OperationKind, OperationState, OperationStatus } from "@goodfiles/contracts";
import { nameInPath } from "@goodfiles/contracts";

const MB = 1024 ** 2;
const GB = 1024 ** 3;

interface Sample {
  kind: OperationKind;
  sample: string;
  source: string;
  target: string;
  state?: OperationState;
  items?: [done: number, total: number];
  bytes: [done: number, total: number];
  speed?: number;
  seconds?: number;
  current?: string;
  change?: Partial<OperationStatus>;
}

let last = 0;

function make(sample: Sample): OperationStatus {
  const [doneItems, totalItems] = sample.items ?? [1, 1];
  const [doneBytes, totalBytes] = sample.bytes;
  const { kind, source, target } = sample;
  return {
    task: ++last,
    operation: { kind, origin: { kind: "user" }, source, target, sample: sample.sample },
    step: "do",
    state: sample.state ?? "running",
    doneItems,
    totalItems,
    doneBytes,
    totalBytes,
    bytesPerSecond: sample.speed ?? 0,
    remainingMs: sample.seconds === undefined ? null : sample.seconds * 1000,
    current: sample.current ?? null,
    conflicts: [],
    failedItems: 0,
    failures: [],
    canUndo: sample.state === "done",
    ...sample.change,
  };
}

const WORK = "D:\\工作";
const ALBUM = `${WORK}\\秋季画册项目`;
const BACKUP = "\\\\nas\\studio\\画册备份";

const facts = (path: string, modifiedMs: number, size: number) => ({
  path,
  kind: "image" as const,
  size,
  modifiedMs,
});

const conflictsOf = (count: number) =>
  Array.from({ length: count }, (_, id) => {
    const name = nameInPath(`2026-10-22_湖畔_00${id + 1}.jpg`);
    return {
      id,
      incoming: facts(`${ALBUM}\\样片\\${name}`, Date.UTC(2026, 11, 28, 9, 30), 8.6 * MB),
      existing: facts(`${BACKUP}\\样片\\${name}`, Date.UTC(2026, 11, 20, 5, 12), 8.4 * MB),
      identical: false,
    };
  });

const main: Sample = {
  kind: "copy",
  sample: "花絮原片",
  source: WORK,
  target: BACKUP,
  items: [26, 42],
  bytes: [115.4 * GB, 186 * GB],
  speed: 112 * MB,
  seconds: 11 * 60 - 20,
  current: `${WORK}\\花絮原片\\C0027.mp4`,
};
const second: Sample = {
  kind: "extract",
  sample: "活动照片.zip",
  source: "D:\\下载",
  target: `${WORK}\\展览`,
  items: [80, 236],
  bytes: [0.86 * GB, 2.5 * GB],
  speed: 186 * MB,
  seconds: 9,
};
const waiting: Sample = {
  kind: "copy",
  sample: "样片",
  source: ALBUM,
  target: BACKUP,
  state: "needsDecision",
  items: [83, 86],
  bytes: [1.1 * GB, 1.2 * GB],
  change: { conflicts: conflictsOf(3) },
};
const finished: Sample[] = [
  {
    kind: "compress",
    sample: "印刷素材",
    source: ALBUM,
    target: `${ALBUM}\\印刷素材.zip`,
    state: "done",
    bytes: [1.1 * GB, 1.1 * GB],
  },
  {
    kind: "copy",
    sample: "版式设计",
    source: ALBUM,
    target: BACKUP,
    state: "done",
    bytes: [1.3 * GB, 1.3 * GB],
  },
  {
    kind: "move",
    sample: "画册版式 V2.pdf",
    source: ALBUM,
    target: `${ALBUM}\\归档`,
    state: "done",
    bytes: [23.9 * MB, 23.9 * MB],
  },
];

const failure = (name: string, code: "inUse" | "accessDenied" | "verificationFailed") => ({
  code,
  path: `${ALBUM}\\合同与报价\\${name}`,
});

const failed = (failures: ReturnType<typeof failure>[]): Sample => ({
  kind: "copy",
  sample: "合同与报价",
  source: ALBUM,
  target: BACKUP,
  state: "partial",
  items: [7 - failures.length, 7],
  bytes: [38 * MB, 42 * MB],
  change: { failedItems: failures.length, failures },
});

/**
 * States of the page: `empty`, `preparing` (with one that waits), `paused`, `failed` (each kind
 * of problem), `ended` (one was cancelled, one failed). Otherwise as in the design.
 */
export function sampleTransfers(state: string | null): OperationStatus[] {
  const none: [number, number] = [0, 0];
  switch (state) {
    case "empty":
      return [];
    case "preparing": {
      const before = { items: none, bytes: none };
      const { speed: _, seconds: __, current: ___, ...plain } = main;
      return [
        { ...plain, ...before, state: "preparing" as const },
        { ...second, ...before, state: "queued" as const, speed: 0 },
      ].map(make);
    }
    case "paused": {
      const { seconds: _, ...rest } = main;
      return [...finished, { ...rest, state: "paused" as const, speed: 0 }, second].map(make);
    }
    case "failed":
      return [
        ...finished,
        main,
        failed([
          failure("报价单.xlsx", "inUse"),
          failure("合同.docx", "accessDenied"),
          failure("附件.pdf", "verificationFailed"),
        ]),
      ].map(make);
    case "ended": {
      const [first, ...others] = finished;
      return [
        ...(first ? [{ ...first, state: "failed" as const }] : []),
        ...others,
        { ...second, state: "cancelled" as const, speed: 0 },
      ].map(make);
    }
    default:
      return [...finished, main, second, waiting].map(make);
  }
}

/** Heights of the curve in the design, in percent. */
const SPEEDS = [
  40, 52, 66, 78, 82, 94, 98, 100, 96, 84, 74, 64, 62, 66, 72, 78, 74, 71, 72, 50, 57, 64, 66, 98,
  92, 82, 86, 90, 90, 84, 77, 62, 63, 64, 70, 76, 86, 82, 82, 83, 88, 96, 100, 99, 92,
];

/** What the main transfer has told so far, up to its present status. */
export function speedsBefore(status: OperationStatus): OperationStatus[] {
  const { state, doneBytes, bytesPerSecond, totalItems } = status;
  if ((state !== "running" && state !== "paused") || totalItems !== main.items?.[1]) return [];
  const top = (bytesPerSecond || 112 * MB) / 92;
  const steps = SPEEDS.map((speed, i) => ({
    ...status,
    state: "running" as const,
    doneBytes: (doneBytes * i) / (SPEEDS.length - 1),
    bytesPerSecond: speed * top,
  }));
  return [...steps, status];
}
