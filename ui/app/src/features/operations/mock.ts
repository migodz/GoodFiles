import type {
  ClipboardFiles,
  ErrorInfo,
  ItemsChanged,
  Operation,
  OperationKind,
  OperationStatus,
  TaskId,
} from "@goodfiles/contracts";
import { HostError } from "../../core/bridge";
import type { MockHandlers, MockHost } from "../../core/mock";
import { startParams } from "../../core/params";
import { changeFiles, openSampleMenu } from "./mock-files";
import { sampleVisual } from "./mock-pictures";
import { sampleRecords, sampleTransfers, speedsBefore } from "./mock-transfers";
import { isEnded } from "./progress";
import { sampleStatus } from "./sample";

/** Sample data of other features changes with an operation. Returns what it changed. */
export type Effect = (
  operation: Operation,
  host: MockHost,
) => Partial<Omit<ItemsChanged, "task">> | undefined;
export const effects: Effect[] = [changeFiles];

const tasks = new Map<TaskId, OperationStatus>();
if (startParams.place?.kind === "transfers") {
  for (const status of sampleTransfers(startParams.state)) tasks.set(status.task, status);
}
let records = sampleRecords(startParams.state);
let lastTask = 100;
openSampleMenu(startParams.state);
let clipboard: ClipboardFiles = { paths: [], effect: "copy" };
let limit: number | null = null;

const KINDS: Partial<Record<Operation["kind"], OperationKind>> = {
  createFolder: "create",
  createFile: "create",
  createFromClipboard: "create",
  createShortcut: "create",
  emptyRecycleBin: "purge",
};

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

const ended = { bytesPerSecond: 0, remainingMs: null, current: null };

function begin(
  host: MockHost,
  kind: OperationKind,
  totalItems: number,
  end: (task: TaskId) => ErrorInfo | undefined,
) {
  const task = ++lastTask;
  const operation = { ...sampleStatus().operation, kind };
  tasks.set(task, sampleStatus({ task, operation, totalItems, hasChanges: false }));
  update(host, task, {});
  setTimeout(() => {
    const failure = end(task);
    if (failure) {
      const failures = [{ id: 1, error: failure }];
      update(host, task, { state: "failed", failedItems: 1, failures });
    } else
      update(host, task, { state: "done", hasChanges: true, doneItems: totalItems, canUndo: true });
  }, 60);
  return { task };
}

/** Fails to undo in the state `undo-fails`, and other apps answer late in `slow-apps`; there is nothing to undo at first. */
export default {
  "shell.clipboard": () => clipboard,
  "shell.setClipboard": ({ items, effect }, host) => {
    // Entries of the sample folder have no path here; the names do not matter for the menu.
    clipboard = { paths: items.map((_, i) => `D:\\工作\\项目 ${i + 1}.txt`), effect };
    host.emit("shell.clipboardChanged", clipboard);
    return {};
  },
  "shell.setClipboardText": () => ({}),
  "shell.open": () => ({}),
  "shell.share": () => ({}),
  "shell.invokeVerb": () => ({}),
  "shell.pick": () => ({ path: "D:\\工作\\归档" }),
  "shell.openWithApps": async () => {
    await new Promise((resolve) => setTimeout(resolve, 300));
    return {
      apps: ["Adobe Acrobat", "Microsoft Edge", "Google Chrome"].map((name, i) => ({
        id: name,
        name,
        recommended: i === 0,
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
    for (const [task, { state }] of tasks) if (isEnded(state)) tasks.delete(task);
    return {};
  },
  "ops.start": ({ operation }, host) =>
    begin(
      host,
      KINDS[operation.kind] ?? (operation.kind as OperationKind),
      countOf(operation),
      (task) => {
        const changed = effects.map((effect) => effect(operation, host)).find(Boolean);
        if (changed) {
          host.emit("ops.itemsChanged", { task, created: [], moved: [], removed: [], ...changed });
        }
        return undefined;
      },
    ),
  "ops.undo": (_, host) => {
    if (startParams.state === "undo-fails")
      return begin(host, "move", 1, () => ({ code: "changed" }));
    throw new HostError({ code: "notFound" });
  },
  "ops.redo": () => {
    throw new HostError({ code: "notFound" });
  },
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
    update(host, task, { state: "cancelled", ...ended });
    return {};
  },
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
