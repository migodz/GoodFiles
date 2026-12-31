import type { AiStatus, Location } from "@goodfiles/contracts";
import { HostError } from "../../core/bridge";
import type { MockHandlers } from "../../core/mock";
import { startParams } from "../../core/params";

/** Nothing can be read: the parts of the host behind it are missing. */
const missing = () => {
  if (startParams.state === "host-missing") throw new HostError({ code: "unavailable" });
};
let quickAccessFailures = startParams.state === "quick-access-fails" ? 1 : 0;

/** More than fit into the list, and some that do not belong there. */
const manyLocations = (): Location[] =>
  (
    [
      ["fixed", "C:\\", "Windows (C:)"],
      [
        "fixed",
        "D:\\",
        "2026 年秋季画册与全部外景拍摄素材的长期归档硬盘，包括样片与修图后的成片 (D:)",
      ],
      ["fixed", "E:\\", "归档 (E:)"],
      ["removable", "F:\\", "存储卡 (F:)"],
      ["network", "\\\\nas\\studio", "工作室 NAS"],
      ["network", "\\\\nas\\home", "个人 NAS"],
      ["network", "\\\\old\\files", "已断开的位置"],
    ] as const
  ).map(([kind, path, label]) => ({
    kind,
    path,
    label,
    online: !path.includes("old"),
    totalBytes: null,
    freeBytes: null,
  }));

let favorites: string[] = [];
let locations: { path: string; enabled: boolean }[] = [];
let ai: AiStatus = {
  enabled: false,
  activeModel: null,
  local: { state: "notInstalled", downloadBytes: 4.2 * 1024 ** 3 },
  cloudConfigured: false,
};

export default {
  "shell.quickAccess": () => {
    missing();
    if (quickAccessFailures-- > 0) throw new HostError({ code: "internal" });
    const names = ["工作", "图片", "下载", "文档", "音乐", "视频"];
    return {
      paths: startParams.state === "no-quick-access" ? [] : names.map((name) => `D:\\${name}`),
    };
  },
  "library.favorites": () => {
    missing();
    return { items: favorites.map((path) => ({ path, folder: true })) };
  },
  "library.setFavorites": ({ paths }) => {
    favorites = paths;
    return {};
  },
  "search.estimateIndexing": ({ paths }) => {
    missing();
    return {
      minutes: paths.map((path) => (path.startsWith("\\\\") ? 12 : path === "C:\\" ? 1 : 2)),
    };
  },
  "search.indexStatus": () => {
    missing();
    const indexed = locations.map((location) => ({
      ...location,
      state: "ready" as const,
      items: 0,
      progress: null,
      updatedMs: null,
      checkMinutes: null,
      partOf: null,
    }));
    return { locations: indexed, excluded: [], pendingContents: 0, paused: false, diskBytes: 0 };
  },
  "search.setLocations": (wanted) => {
    locations = wanted.locations;
    return {};
  },
  "ai.status": (_, host) => {
    missing();
    if (startParams.state === "many-locations") {
      host.emit("browse.locationsChanged", { items: manyLocations() });
    }
    return ai;
  },
  "ai.installLocal": (_, host) => {
    ai = { ...ai, local: { state: "downloading", doneBytes: 0, totalBytes: 4.2 * 1024 ** 3 } };
    host.emit("ai.statusChanged", ai);
    return {};
  },
} satisfies MockHandlers;
