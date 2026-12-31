import type {
  ClipboardFiles,
  ErrorInfo,
  ItemsChanged,
  MenuCommand,
  Operation,
  OperationKind,
  OperationStatus,
  OperationStep,
  OperationSummary,
  TaskId,
} from "@goodfiles/contracts";
import { HostError } from "../../core/bridge";
import type { MockHandlers, MockHost } from "../../core/mock";
import { startParams } from "../../core/params";
import { checkRefs } from "../folder/mock";
import { reviewConflicts } from "./conflict/store";
import { archiveDelay, archiveEntries, archiveFailure, archivePreview } from "./mock-archives";
import { changeFiles, openSampleMenu, summaryOf } from "./mock-files";
import { sampleVisual } from "./mock-pictures";
import {
  sampleConflicts,
  sampleRecord,
  sampleRecords,
  sampleTransfers,
  speedsBefore,
} from "./mock-transfers";
import { isEnded } from "./progress";
import { sampleStatus } from "./sample";
import { useTasks } from "./tasks";

/** Sample data of other features changes with an operation. Returns what it changed. */
export type Effect = (
  operation: Operation,
  host: MockHost,
  task: TaskId,
) => Partial<Omit<ItemsChanged, "task">> | undefined;
export const effects: Effect[] = [changeFiles];

const tasks = new Map<TaskId, OperationStatus>();
if (startParams.place?.kind === "transfers") {
  for (const status of sampleTransfers(startParams.state)) tasks.set(status.task, status);
}
let records = sampleRecords(startParams.state);
let lastTask = 100;
openSampleMenu(startParams.state);
if (startParams.state?.startsWith("conflict") && tasks.has(3)) {
  // As soon as the interface knows of it.
  const stop = useTasks.subscribe(({ loaded }) => {
    if (!loaded) return;
    stop();
    void reviewConflicts(3);
  });
}
let clipboard: ClipboardFiles = { paths: [], effect: "copy", version: 0, content: "text" };
let limit: number | null = null;

const KINDS: Partial<Record<Operation["kind"], OperationKind>> = {
  createFolder: "create",
  createFile: "create",
  createFromClipboard: "create",
  createShortcut: "create",
  emptyRecycleBin: "purge",
};

/** How long everything takes in the state `long`. */
const LONG_MS = 5000;

const FOREVER: ReadonlySet<OperationKind> = new Set(["deletePermanently", "purge"]);

const countOf = (operation: Operation): number =>
  "items" in operation ? Math.max(operation.items.length, 1) : 1;

function find(task: TaskId): OperationStatus {
  const status = tasks.get(task);
  if (!status) throw new HostError({ code: "notFound" });
  return status;
}

function update(host: MockHost, task: TaskId, change: Partial<OperationStatus>): void {
  const status = { ...find(task), ...change };
  tasks.set(task, status);
  host.emit("ops.statusChanged", status);
}

/** These items need no more attention; without a list, none does. */
function settle(host: MockHost, task: TaskId, ids: number[] | null) {
  const failures = find(task).failures.filter(({ id }) => ids !== null && !ids.includes(id));
  const state = failures.length > 0 ? "partial" : "done";
  update(host, task, { state, failures, failedItems: failures.length });
  return {};
}

/** The last conflict is only told once the others are answered, which takes its time. */
const LATER = "conflicts-for-good-slow";

/** How the operations go on that wait for decisions. */
const goOn = new Map<TaskId, () => void>();

const ended = { bytesPerSecond: 0, remainingMs: null, current: null };

const STEP_MS = 250;

/** Tells how far it is until it ends after `total` milliseconds. */
function work(host: MockHost, task: TaskId, total: number): void {
  let done = 0;
  const timer = setInterval(() => {
    done += STEP_MS;
    const { state } = find(task);
    if (isEnded(state) || done >= total) return clearInterval(timer);
    if (state !== "running") return;
    const totalBytes = 1024 ** 3;
    const doneBytes = (totalBytes * done) / total;
    update(host, task, {
      totalBytes,
      doneBytes,
      bytesPerSecond: (totalBytes / total) * 1000,
      remainingMs: total - done,
    });
  }, STEP_MS);
}

function begin(
  host: MockHost,
  kind: OperationKind,
  totalItems: number,
  end: (task: TaskId) => ErrorInfo | undefined,
  about: Partial<OperationSummary> = {},
  delay = 60,
  step: OperationStep = "do",
) {
  const task = ++lastTask;
  const operation = { ...sampleStatus().operation, kind, ...about };
  tasks.set(task, sampleStatus({ task, operation, step, totalItems, hasChanges: false }));
  update(host, task, {});
  const finish = () => {
    if (isEnded(find(task).state)) return;
    const failure = end(task);
    if (failure) {
      const failures = [{ id: 1, error: failure }];
      const hasChanges = startParams.state === "denied-partly" && failure.code === "accessDenied";
      update(host, task, {
        state: hasChanges ? "partial" : "failed",
        failedItems: 1,
        failures,
        hasChanges,
      });
    } else {
      update(host, task, {
        state: "done",
        hasChanges: find(task).skippedItems < find(task).totalItems,
        doneItems: totalItems,
        canUndo: step !== "undo" && !FOREVER.has(kind),
        entry: step === "do" ? `task-${task}` : null,
      });
      if (step === "do") records = [sampleRecord(`task-${task}`, operation), ...records];
    }
  };
  if (startParams.state === "long" && delay > 1000) work(host, task, delay);
  const conflicts = kind === "copy" || kind === "move" ? sampleConflicts(startParams.state) : [];
  if (conflicts.length === 0) setTimeout(finish, delay);
  else {
    goOn.set(task, finish);
    const question = () =>
      update(host, task, {
        state: "needsDecision",
        hasChanges: startParams.state === "conflicts-late",
        totalItems: conflicts.length,
        conflicts: conflicts.slice(0, startParams.state === LATER ? -1 : undefined),
        openConflicts: conflicts.length,
      });
    if (startParams.state === "conflicts-slow") setTimeout(question, 800);
    else question();
    // The first file is another one by then, and the recycle bin does not take it.
    if (startParams.state === "conflicts-change") {
      setTimeout(() => {
        const [first, ...others] = conflicts;
        if (!first) return;
        const changed = { ...first, id: 11, replacedIsKept: false };
        update(host, task, { conflicts: [changed, ...others] });
      }, 1000);
    }
  }
  return { task };
}

/**
 * Nothing can be deleted without administrator rights in the state `denied`, and the recycle bin
 * takes nothing in `too-large`, and only one item less than all in `too-large-partly`. In `denied-changes`, names and attributes cannot be changed.
 */
function refuse(host: MockHost, operation: Operation) {
  const { state } = startParams;
  const code = state === "denied" ? "accessDenied" : state === "too-large" ? "noRecycleBin" : null;
  const isChange = operation.kind === "setAttributes" || operation.kind === "rename";
  if (state === "restore-fails" && operation.kind === "restore" && operation.target === null) {
    const task = ++lastTask;
    tasks.set(task, sampleStatus({ task, hasChanges: false }));
    const failures = [{ id: 1, error: { code: "notFound" } as const }];
    setTimeout(() => update(host, task, { state: "failed", failures, failedItems: 1 }), 60);
    return { task };
  }
  if (state === "too-large-partly" && operation.kind === "recycle" && operation.items.length > 1) {
    const task = ++lastTask;
    const about = {
      ...sampleStatus().operation,
      ...summaryOf(operation),
      kind: "recycle" as const,
    };
    const path = `D:\\工作\\秋季画册项目\\${REFUSED[0]}`;
    tasks.set(task, sampleStatus({ task, operation: about, hasChanges: false }));
    update(host, task, {
      state: "partial",
      hasChanges: true,
      canUndo: true,
      entry: `task-${task}`,
      doneItems: operation.items.length - 1,
      failures: [{ id: 1, error: { code: "noRecycleBin", path } }],
      failedItems: 1,
    });
    return { task };
  }
  if (isChange ? state !== "denied-changes" : code === null || operation.kind !== "recycle") {
    return undefined;
  }
  const task = ++lastTask;
  const items = "items" in operation ? operation.items : [null];
  const failures = items.map((_, id) => ({
    id,
    error: {
      code: code ?? "accessDenied",
      path: `D:\\工作\\秋季画册项目\\${REFUSED[id] ?? id}`,
    } as const,
  }));
  tasks.set(task, sampleStatus({ task, hasChanges: false }));
  update(host, task, { state: "failed", failures, failedItems: failures.length });
  return { task };
}

/** What was done since the start, the last first. What was there before stays as it is. */
function reverse(host: MockHost, step: "undo" | "redo") {
  const own = records.filter(({ id }) => id.startsWith("task-"));
  const found =
    step === "redo"
      ? own.find(({ undone }) => undone)
      : own.find(({ undone, canUndo }) => canUndo && !undone);
  if (!found) throw new HostError({ code: "notFound" });
  const undone = step === "undo";
  records = records.map((each) => (each === found ? { ...each, undone, canUndo: !undone } : each));
  return begin(host, found.operation.kind, found.items, () => undefined, found.operation, 60, step);
}

const REFUSED = ["画册版式 V3.pdf", "印刷报价.xlsx"];

function start(operation: Operation, host: MockHost) {
  return (
    refuse(host, operation) ??
    begin(
      host,
      KINDS[operation.kind] ?? (operation.kind as OperationKind),
      countOf(operation),
      (task) => {
        if (startParams.state === "denied-partly" && operation.kind === "setAttributes") {
          // The folder itself has them.
          for (const effect of effects) effect(operation, host, task);
          return { code: "accessDenied", path: "D:\\工作\\合同.docx" };
        }
        if (
          startParams.state === "denied-paste" &&
          "target" in operation &&
          "options" in operation
        ) {
          return { code: "accessDenied", path: operation.target };
        }
        const failure = archiveFailure(operation);
        if (failure) return failure;
        if (operation.kind === "restoreVersion" && startParams.state === "denied-version") {
          return { code: "accessDenied", path: operation.target };
        }
        if (operation.kind === "restoreVersion" && startParams.state === "no-bin") {
          return { code: "noRecycleBin" };
        }
        const changed = effects.map((effect) => effect(operation, host, task)).find(Boolean);
        if (changed) {
          host.emit("ops.itemsChanged", {
            task,
            startedMs: 0,
            destination: null,
            created: [],
            moved: [],
            removed: [],
            restored: [],
            continues: false,
            ...changed,
          });
        }
        return undefined;
      },
      {
        ...summaryOf(operation),
        target:
          operation.kind === "compress"
            ? operation.archive
            : "target" in operation
              ? operation.target
              : null,
      },
      ["slow-operations", "denied-paste", "rename-slow"].includes(startParams.state ?? "")
        ? 800
        : startParams.state === "long"
          ? LONG_MS
          : archiveDelay(operation),
    )
  );
}

/** Fails to undo in the state `undo-fails`, and other apps answer late in `slow-apps`; there is nothing to undo at first. */
export default {
  "shell.clipboard": () => clipboard,
  "shell.setClipboard": ({ items, effect }, host) => {
    // Entries of the sample folder have no path here; the names do not matter for the menu.
    clipboard = {
      paths: items.map((_, i) => `D:\\工作\\项目 ${i + 1}.txt`),
      effect,
      version: clipboard.version + 1,
      content: null,
    };
    host.emit("shell.clipboardChanged", clipboard);
    return {};
  },
  "shell.setClipboardText": () => ({}),
  "shell.finishPaste": ({ version, effect }, host) => {
    // Something else may have been cut meanwhile.
    if (effect === "move" && version === clipboard.version) {
      clipboard = { ...clipboard, paths: [], version: clipboard.version + 1 };
      host.emit("shell.clipboardChanged", clipboard);
    }
    return {};
  },
  "shell.open": () => ({}),
  "shell.notify": () => ({}),
  "shell.performAction": () => ({ drive: null }),
  /** Chooses what the state says after `system-`, a moment later. */
  "shell.showSystemMenu": async () => {
    const [, command = null] = /^system-(.*)/.exec(startParams.state ?? "") ?? [];
    if (command) await new Promise((resolve) => setTimeout(resolve, 600));
    return { command: command as MenuCommand | null };
  },
  "shell.shortcut": () => ({
    target: "D:\\工作\\秋季画册项目\\印刷素材.zip",
    arguments: "",
    startIn: "",
    comment: "",
    window: "normal",
  }),
  "shell.setShortcut": () => ({}),
  "shell.newFileTypes": () => ({
    types: [
      { extension: ".accdb", label: "Microsoft Access 数据库", icon: null, template: null },
      { extension: ".docx", label: "Microsoft Word 文档", icon: null, template: null },
      { extension: ".pptx", label: "Microsoft PowerPoint 演示文稿", icon: null, template: null },
      { extension: ".txt", label: "文本文档", icon: null, template: null },
      { extension: ".xlsx", label: "Microsoft Excel 工作表", icon: null, template: null },
    ],
  }),
  "shell.share": () => ({}),
  "shell.invokeVerb": () => ({}),
  "shell.pick": () => ({ path: "D:\\工作\\归档" }),
  "shell.openWithApps": async () => {
    await new Promise((resolve) => setTimeout(resolve, 300));
    return {
      apps: ["Adobe Acrobat", "Microsoft Edge", "Google Chrome"].map((name, i) => ({
        id: name,
        name,
        default: i === 0,
        recommended: i === 0,
        icon: null,
      })),
    };
  },
  "shell.menu": async () => {
    await new Promise((resolve) =>
      setTimeout(resolve, startParams.state === "slow-apps" ? 1500 : 500),
    );
    const verb = { icon: null, enabled: true, children: [] };
    return {
      menu: 1,
      verbs: [
        { ...verb, id: 1, label: "使用 7-Zip 打开" },
        { ...verb, id: 2, label: "上传到网盘" },
        { ...verb, id: 3, label: "扫描病毒", enabled: false },
      ],
    };
  },
  "media.visuals": ({ items }) => ({ items: items.map(sampleVisual) }),
  "media.release": () => ({}),
  "ops.list": () => ({ items: [...tasks.values()] }),
  "ops.speedHistory": ({ task }) => ({ points: speedsBefore(find(task)) }),
  "ops.journal": ({ before, limit: most }) => {
    const from = before === null ? 0 : records.findIndex(({ id }) => id === before) + 1;
    return { entries: records.slice(from, from + most) };
  },
  "ops.clearTransfers": () => {
    records = [];
    for (const [task, { state, failures }] of tasks) {
      // Those with failures can still be tried again.
      if (isEnded(state) && failures.length === 0) tasks.delete(task);
    }
    return {};
  },
  "ops.start": ({ operation }, host) => {
    if ("items" in operation) checkRefs(operation.items);
    return start(operation, host);
  },
  "ops.undoEntry": ({ entry }, host) => {
    const record = records.find(({ id }) => id === entry);
    if (!record?.canUndo) throw new HostError({ code: "notFound" });
    records = records.map((each) =>
      each === record ? { ...each, undone: true, canUndo: false } : each,
    );
    const { operation, items } = record;
    return begin(host, operation.kind, items, () => undefined, operation, 60, "undo");
  },
  "media.preview": () => ({ version: "1", preview: archivePreview() }),
  "media.archiveEntries": archiveEntries,
  "ops.undo": (_, host) => {
    if (startParams.state === "undo-fails")
      return begin(host, "move", 1, () => ({ code: "changed" }), {}, 60, "undo");
    return reverse(host, "undo");
  },
  "ops.redo": (_, host) => reverse(host, "redo"),
  "ops.pause": ({ task }, host) => {
    update(host, task, {
      state: "paused",
      paused: { kind: "user" },
      bytesPerSecond: 0,
      remainingMs: null,
    });
    return {};
  },
  "ops.resume": ({ task }, host) => {
    update(host, task, { state: "running", paused: null });
    return {};
  },
  "ops.cancel": ({ task }, host) => {
    // Some of them have their new names by then.
    const some = startParams.state === "rename-slow";
    const entry = `task-${task}`;
    const done = some && { doneItems: 3, hasChanges: true, canUndo: true, entry };
    update(host, task, { state: "cancelled", ...ended, ...done });
    return {};
  },
  "ops.resolve": async ({ task, decisions, rest, replaceForGood }, host) => {
    // Reading the target again takes its time.
    if (startParams.state === LATER) {
      await new Promise((done) => setTimeout(done, 1000));
    }
    const { conflicts: told, openConflicts, skippedItems } = find(task);
    const open = told.length < openConflicts ? sampleConflicts(startParams.state) : told;
    const isKept = rest !== "replace" && rest !== "keepNewer";
    const resolutions = open.map(({ id, replacedIsKept }) => {
      const own = decisions.find(({ conflict }) => conflict === id)?.resolution;
      return own ?? (isKept || replacedIsKept || replaceForGood ? rest : null);
    });
    const conflicts = open.filter((_, i) => !resolutions[i]);
    const state = conflicts.length > 0 ? "needsDecision" : "running";
    update(host, task, {
      conflicts,
      openConflicts: conflicts.length,
      state,
      skippedItems: skippedItems + resolutions.filter((each) => each === "skip").length,
    });
    if (state === "running") {
      const finish = goOn.get(task) ?? (() => update(host, task, { state: "done", ...ended }));
      setTimeout(finish, 60);
    }
    return {};
  },
  "browse.measure": ({ measure, items }) => ({
    measure,
    files: 12 * items.length,
    folders: 0,
    bytes: Math.round(96.4 * 1024 ** 2) * items.length,
    diskBytes: Math.round(96.4 * 1024 ** 2) * items.length,
    unreadable: startParams.state === "unreadable" ? 2 : 0,
  }),
  "browse.stopMeasure": () => ({}),
  "ops.changeTarget": ({ task, target }, host) => {
    const { operation } = find(task);
    update(host, task, { operation: { ...operation, target }, state: "running", paused: null });
    return {};
  },
  "ops.retryFailed": ({ task, failures }, host) => settle(host, task, failures),
  "ops.retryElevated": ({ task, failures }, host) => settle(host, task, failures),
  "ops.skipFailed": ({ task, failures }, host) => settle(host, task, failures),
  "ops.failures": ({ task, offset, limit: most }) => ({
    items: find(task).failures.slice(offset, offset + most),
  }),
  "ops.blockers": () => ({ apps: [{ name: "Microsoft Excel", processId: 4120 }] }),
  "ops.speedLimit": () => ({ bytesPerSecond: limit }),
  "ops.setSpeedLimit": ({ bytesPerSecond }) => {
    limit = bytesPerSecond;
    return {};
  },
} satisfies MockHandlers;
