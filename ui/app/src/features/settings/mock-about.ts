import type { OperationState, OperationStatus, UpdateStatus } from "@goodfiles/contracts";
import { HostError } from "../../core/bridge";
import type { MockHandlers, MockHost } from "../../core/mock";
import { now, startParams } from "../../core/params";

const { state } = startParams;
const version = "1.1.0";
const checkedThisMorning = () => {
  const time = now();
  time.setHours(9, 30, 0, 0);
  return time.getTime();
};

/** By `state` in the address. */
const samples: Record<string, UpdateStatus> = {
  "update-idle": { state: "idle" },
  "update-checking": { state: "checking" },
  "update-available": { state: "available", version },
  "update-downloading": { state: "downloading", version, percent: 42 },
  "update-ready": { state: "ready", version },
  "update-transfers": { state: "ready", version },
  "update-check-fails": { state: "checkFailed" },
  "update-install-fails": { state: "installFailed", version },
  "update-managed": { state: "managed" },
};
let status: UpdateStatus = samples[state ?? ""] ?? {
  state: "latest",
  checkedMs: checkedThisMorning(),
};

const pause = (ms: number) => new Promise((done) => setTimeout(done, ms));
function become(host: MockHost, next: UpdateStatus): void {
  status = next;
  host.emit("app.updateStatusChanged", next);
}

async function download(host: MockHost): Promise<void> {
  for (const percent of [0, 35, 80]) {
    become(host, { state: "downloading", version, percent });
    await pause(400);
  }
  become(host, { state: "ready", version });
}

async function check(host: MockHost): Promise<void> {
  become(host, { state: "checking" });
  await pause(600);
  if (state !== "update-idle") return become(host, { state: "latest", checkedMs: Date.now() });
  const stored = JSON.parse(sessionStorage.getItem("settings") ?? "{}");
  if (stored["settings.autoUpdate"] === false) become(host, { state: "available", version });
  else await download(host);
}

const transfer = (task: number, now: OperationState): OperationStatus => ({
  task,
  operation: { kind: "copy", origin: { kind: "user" }, source: null, target: null, sample: null },
  step: "do",
  state: now,
  doneItems: 3,
  totalItems: 12,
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
let transfers =
  state === "update-transfers" ? [transfer(8001, "running"), transfer(8002, "paused")] : [];

/**
 * `update-*` as above. In `update-idle` a check finds a new version. The event `transfers-end`
 * ends those of `update-transfers`. In `backup-broken` the file to import is damaged.
 */
export const aboutHandlers: MockHandlers = {
  "app.updateStatus": () => status,
  "app.checkForUpdate": (_, host) => {
    void check(host);
    return status;
  },
  "app.downloadUpdate": (_, host) => {
    void download(host);
    return status;
  },
  "app.installUpdate": () => {
    if (transfers.some((each) => each.state !== "done")) throw new HostError({ code: "inUse" });
    sessionStorage.setItem("restarted", "yes");
    return {};
  },
  "ops.list": (_, host) => {
    addEventListener(
      "transfers-end",
      () => {
        transfers = transfers.map((each) => ({ ...each, state: "done" }));
        for (const each of transfers) host.emit("ops.statusChanged", each);
      },
      { once: true },
    );
    return { items: transfers };
  },
  "settings.export": async ({ path }) => {
    await pause(40);
    if (state === "disk-full") throw new HostError({ code: "diskFull" });
    sessionStorage.setItem("exported", path);
    return {};
  },
};
