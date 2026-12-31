import type { JournalEntry, OperationKind, Origin } from "@goodfiles/contracts";
import { HostError } from "../../core/bridge";
import type { MockHandlers } from "../../core/mock";
import { now, startParams } from "../../core/params";

const { state } = startParams;
const HOUR = 3_600_000;
const you: Origin = { kind: "user" };
const ai: Origin = { kind: "ai", plan: "1" };
const app = (client: string): Origin => ({ kind: "mcp", client, plan: "1" });

type Sample = [
  kind: OperationKind,
  items: number,
  sample: string | null,
  target: string | null,
  origin?: Origin,
];
const OTHER: Sample = ["checksum", 1, null, null];
const samples: readonly Sample[] = [
  ["move", 12, "湖面_01.jpg", "D:\\工作\\秋季画册项目\\样片"],
  ["rename", 24, "DSC_0412.jpg", null, ai],
  ["copy", 1, "印刷预算.xlsx", "D:\\工作\\归档"],
  ["recycle", 1, "封面备选.png", null],
  ["arrange", 86, null, "D:\\下载", app("desk")],
  ["create", 1, "版式设计", "D:\\工作\\秋季画册项目"],
  ["compress", 8, "样片", "D:\\工作\\秋季画册项目\\印刷素材.zip"],
  ["extract", 1, "素材.zip", "D:\\工作\\参考资料"],
  ["deletePermanently", 1204, null, null],
  ["restore", 3, "采访录音.m4a", null],
  ["synchronise", 42, null, "\\\\nas\\studio"],
  ["setAttributes", 5, "图片清单.json", null],
  ["rename", 1, "项目计划书 旧.docx", null],
  [
    "move",
    1,
    "《山与水》摄影画册 2026 年秋季外景拍摄素材整理说明（含拍摄地点、天气、镜头参数与后期调色要求）.docx",
    "D:\\工作\\归档",
    app("gone"),
  ],
];

let journal: JournalEntry[] = Array.from(
  { length: state === "history-long" ? 5000 : 130 },
  (_, i) => {
    const [kind, items, sample, target, origin = you] = samples[i % samples.length] ?? OTHER;
    const final = kind === "deletePermanently" || i > 100;
    return {
      id: String(i),
      atMs: now().getTime() - 18 * 60_000 - i * 5 * HOUR,
      operation: { kind, origin, source: null, target, sample },
      items,
      undone: i === 3,
      canUndo: i !== 3 && !final,
    };
  },
);
if (state === "history-empty") journal = [];

const soon = (ms = 40) => new Promise((done) => setTimeout(done, ms));
let failures = state === "history-fails" ? 1 : 0;
let task = 7000;

const refused = new Set<string>();
/** `name` is what is cleared. */
const clears = async (name: string) => {
  await soon(state === "history-clear-slow" ? 1000 : 40);
  const first = state === "history-in-use-once" && !refused.has(name);
  refused.add(name);
  if (first || (state === "history-in-use" && LOCKED.has(name))) {
    throw new HostError({ code: "inUse" });
  }
  return {};
};
const LOCKED: ReadonlySet<string> = new Set(["journal", "folders"]);

/** Whether an assistant has been asked about before. */
let asked = false;

/**
 * `history-empty`, `history-long`, `history-slow`, `history-fails` (reads on the second try),
 * `history-breaks` (the second part cannot be read the first time), `history-changed` (nothing
 * can be undone), `history-undo-slow`, `history-in-use` (some of it cannot be cleared),
 * `history-in-use-once` (nothing can be cleared the first time), `history-clear-slow`,
 * `apps-connected`, `apps-cloud` (with a model that is not on this device) and `apps-unknown`
 * (the same, but that can be read only on the second try).
 */
export const activityHandlers: MockHandlers = {
  "ops.journal": async ({ limit, before }) => {
    await soon(state === "history-slow" ? 1000 : 40);
    if (failures > 0) {
      failures -= 1;
      throw new HostError({ code: "internal" });
    }
    if (state === "history-breaks" && before === null) failures = 1;
    const from = before === null ? 0 : journal.findIndex(({ id }) => id === before) + 1;
    return { entries: journal.slice(from, from + limit) };
  },
  "ops.undoEntry": async ({ entry }, host) => {
    const found = journal.find(({ id }) => id === entry);
    if (!found) throw new HostError({ code: "notFound" });
    if (state === "history-changed") throw new HostError({ code: "superseded" });
    task += 1;
    const own = task;
    setTimeout(
      () => {
        journal = journal.map((each) =>
          each.id === entry ? { ...each, undone: true, canUndo: false } : each,
        );
        host.emit("ops.statusChanged", {
          task: own,
          operation: found.operation,
          step: "undo",
          state: "done",
          doneItems: found.items,
          totalItems: found.items,
          doneBytes: 0,
          totalBytes: 0,
          bytesPerSecond: 0,
          remainingMs: null,
          current: null,
          conflicts: [],
          failedItems: 0,
          failures: [],
          canUndo: false,
        });
      },
      state === "history-undo-slow" ? 1200 : 60,
    );
    return { task: own };
  },
  "ops.clearJournal": async () => {
    await clears("journal");
    journal = [];
    return {};
  },
  "library.clearRecent": () => clears("recent"),
  "library.clearTagChanges": () => clears("tags"),
  "browse.clearCached": () => clears("folders"),
  ...((state === "apps-connected" || state === "apps-cloud" || state === "apps-unknown") && {
    "mcp.status": () => ({
      enabled: true,
      connectCommand: "goodfiles mcp",
      clients: ["desk", "editor"].map((id) => ({
        id,
        name: id === "desk" ? "Desk Assistant" : "Code Editor",
        access: "readAndOrganise" as const,
        folders: ["D:\\工作"],
        lastUsedMs: null,
      })),
    }),
  }),
  ...((state === "apps-cloud" || state === "apps-unknown") && {
    "ai.status": () => {
      if (state === "apps-unknown" && !asked) {
        asked = true;
        throw new HostError({ code: "internal" });
      }
      return {
        enabled: true,
        activeModel: "Sample model",
        local: { state: "notInstalled" as const, downloadBytes: 0 },
        cloudConfigured: true,
      };
    },
  }),
};
