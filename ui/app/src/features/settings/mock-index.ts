import type { IndexedLocation, IndexState, IndexStatus } from "@goodfiles/contracts";
import { HostError } from "../../core/bridge";
import type { MockHandlers, MockHost } from "../../core/mock";
import { now, startParams } from "../../core/params";
import { isSame, isWithin } from "./paths";

const { state } = startParams;
const MB = 1024 ** 2;
const updatedMs = now().getTime() - 2 * 60_000;

const location = (path: string, items: number, more: Partial<IndexedLocation> = {}) => ({
  path,
  enabled: true,
  state: "ready" as IndexState,
  items,
  progress: null,
  updatedMs,
  checkMinutes: null,
  partOf: null,
  ...more,
});

const drives = [
  location("C:\\", 486_120),
  location("D:\\", 612_904),
  location("\\\\nas\\studio", 185_282, { checkMinutes: 30 }),
] as const;
const [c, d, nas] = drives;

/** Locations by state, given as `state` in the address. */
const samples: Record<string, readonly IndexedLocation[]> = {
  "index-building": [
    c,
    { ...d, state: "building", progress: 0.42, items: 257_410 },
    { ...nas, state: "building", progress: 0.1, items: 18_530 },
  ],
  "index-beginning": drives.map((each) => ({
    ...each,
    state: "notIndexed",
    items: 0,
    updatedMs: null,
  })),
  "index-rebuilding": drives.map((each) => ({ ...each, state: "rebuilding", progress: 0.62 })),
  "index-updating": [c, { ...d, state: "updating" }, nas],
  "index-failed": [c, { ...d, state: "failed" }, nas],
  "index-offline": [
    { ...nas, state: "offline" },
    { ...c, enabled: false },
  ],
  "index-none": drives.map((each) => ({ ...each, enabled: false })),
  "index-nested": [
    c,
    d,
    { ...nas, state: "offline" },
    location(
      "E:\\素材\\Reference photographs for the autumn catalogue, first and second selection",
      0,
      {
        enabled: false,
      },
    ),
    location("D:\\工作\\参考资料", 0, { enabled: false, partOf: "D:\\" }),
  ],
};

let status: IndexStatus = {
  locations: [...(samples[state ?? ""] ?? drives)],
  excluded:
    state === "index-nested"
      ? [
          "D:\\财务",
          "D:\\工作\\归档\\2024\\Contracts and quotations of the autumn catalogue\\证件扫描件",
        ]
      : ["D:\\财务", "D:\\个人\\证件"],
  pendingContents: 0,
  paused: state === "index-paused",
  diskBytes: state === "index-beginning" ? 0 : 412 * MB,
};

const soon = (ms = 40) => new Promise((done) => setTimeout(done, ms));
function change(host: MockHost, changed: Partial<IndexStatus>): void {
  status = { ...status, ...changed };
  host.emit("search.indexStatusChanged", status);
}
const all = (next: IndexState, progress: number | null = null) => ({
  locations: status.locations.map((each) =>
    each.enabled && each.state !== "offline"
      ? { ...each, state: next, progress, updatedMs: now().getTime() }
      : each,
  ),
});

const ITEMS: Record<string, [files: number, folders: number]> = {
  "D:\\财务": [1168, 36],
  "D:\\个人\\证件": [36, 0],
};

const stopped = new Set<number>();

/**
 * `index-unavailable` has no index at all, `index-slow` takes half a second for each change, and
 * `index-refuses` makes none. `index-counts-slow` counts a folder in one second. The folder that is picked is `picked` in the `sessionStorage`.
 */
export const indexHandlers: MockHandlers = {
  "search.indexStatus": () => {
    if (state === "index-unavailable") throw new HostError({ code: "unavailable" });
    return status;
  },
  "search.setLocations": async ({ locations, excluded }, host) => {
    await soon(state === "index-slow" ? 500 : 40);
    if (state === "index-refuses") throw new HostError({ code: "diskFull" });
    const next = locations.map(({ path, enabled }): IndexedLocation => {
      const before = status.locations.find((each) => each.path === path);
      const around = locations.find(
        (other) => other.enabled && !isSame(other.path, path) && isWithin(path, other.path),
      );
      return {
        ...(before ?? location(path, 1204)),
        enabled,
        partOf: around?.path ?? null,
      };
    });
    change(host, { locations: next, excluded });
    return {};
  },
  "search.pauseIndexing": async ({ paused }, host) => {
    await soon();
    change(host, { paused });
    return {};
  },
  "search.rebuild": async (_, host) => {
    await soon();
    if (state === "index-refuses") throw new HostError({ code: "diskFull" });
    setTimeout(() => change(host, { paused: false, ...all("rebuilding", 0.3) }), 50);
    setTimeout(() => change(host, all("rebuilding", 0.8)), 1200);
    setTimeout(() => change(host, all("ready")), 2400);
    return {};
  },
  "shell.pick": async () => {
    await soon();
    return { path: sessionStorage.getItem("picked") };
  },
  "browse.measure": async ({ measure, items: [item] }) => {
    await soon(state === "index-counts-slow" ? 1000 : 40);
    if (stopped.has(measure)) throw new HostError({ code: "cancelled" });
    const path = item?.kind === "path" ? item.path : "";
    if (state === "index-nested") throw new HostError({ code: "notFound" });
    const [files, folders] = ITEMS[path] ?? [120, 4];
    return { measure, files, folders, bytes: 0, diskBytes: 0, unreadable: 0 };
  },
  "browse.stopMeasure": ({ measure }) => {
    stopped.add(measure);
    return {};
  },
};
