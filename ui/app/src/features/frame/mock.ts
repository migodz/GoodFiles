import { HostError } from "../../core/bridge";
import type { MockHandlers } from "../../core/mock";
import { startParams } from "../../core/params";

const GB = 1024 ** 3;

let failures = startParams.state === "locations-fail" ? 1 : 0;

export default {
  "browse.locations": () => {
    if (failures-- > 0) throw new HostError({ code: "internal" });
    return {
      items: [
        ["fixed", "C:\\", "Windows (C:)", 512, 168],
        ["fixed", "D:\\", "Data (D:)", 1024, 412],
        ["network", "\\\\nas\\studio", "Studio NAS", 4096, 1434],
      ]
        .filter(() => startParams.state !== "no-locations")
        .map(([kind, path, label, total, free]) => ({
          kind: kind as "fixed" | "network",
          path: String(path),
          label: String(label),
          online: true,
          totalBytes: Number(total) * GB,
          freeBytes: Number(free) * GB,
        })),
    };
  },
} satisfies MockHandlers;
