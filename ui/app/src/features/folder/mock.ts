import type { ErrorCode, FileKind, ItemRef, ViewSpec } from "@goodfiles/contracts";
import { encodeEntries, encodeOrder, type SampleEntry } from "@goodfiles/contracts/testing";
import { HostError } from "../../core/bridge";
import type { MockHandlers, MockHost } from "../../core/mock";
import { now, startParams } from "../../core/params";
import { breadcrumbsOf } from "./path";

const KB = 1024;
const MB = KB * KB;
const DAY = 86_400_000;

const sample: [name: string, kind: FileKind, size: number, daysAgo: number][] = [
  ["样片", "folder", 0, 1],
  ["版式设计", "folder", 0, 2],
  ["合同与报价", "folder", 0, 4],
  ["归档", "folder", 0, 30],
  ["项目计划书.docx", "document", 1.2 * MB, 0],
  ["印刷预算.xlsx", "spreadsheet", 86 * KB, 1],
  ["画册版式 V3.pdf", "pdf", 24.6 * MB, 2],
  ["封面设计.psd", "design", 312 * MB, 2],
  ["封面备选.png", "image", 8.4 * MB, 2],
  ["拍摄脚本.md", "text", 14 * KB, 4],
  ["采访录音.m4a", "audio", 38.2 * MB, 6],
  ["花絮剪辑.mp4", "video", 486 * MB, 7],
  ["图片清单.json", "code", 22 * KB, 8],
  ["印刷素材.zip", "archive", 1.1 * 1024 * MB, 8],
  ["Brand Guidelines.pptx", "presentation", 18.3 * MB, 400],
];

const LONG =
  "《山与水》摄影画册 2026 年秋季外景拍摄素材整理说明（含拍摄地点、天气、镜头参数与后期调色要求，经编辑部与印刷厂共同确认的最终版本）.docx";

/** Sample files in the order of their names, so that sorting many copies stays cheap. */
const byName = [...sample, [LONG, "document", 640 * KB, 3] as const].toSorted((a, b) =>
  a[0].localeCompare(b[0], "zh-CN"),
);

function entries(): SampleEntry[] {
  if (startParams.state === "empty") return [];
  const count = startParams.rows || byName.length;
  const time = now().getTime();
  return Array.from({ length: count }, (_, i) => {
    const [name, kind, size, days] = byName[i % byName.length] ?? ["", "other", 0, 0];
    const copy = i < byName.length ? name : name.replace(/(\.\w+)?$/, ` ${i}$1`);
    return {
      name: copy,
      kind,
      ...(kind !== "folder" && { size: Math.round(size) }),
      modifiedMs: time - days * DAY,
    };
  });
}

interface Open {
  revision: number;
  /** By entry number. `null` for a file that is gone; its number is not used again. */
  entries: (SampleEntry | null)[];
  view: ViewSpec;
  stopped?: boolean;
}

/** Between the first part of a folder and what follows it. */
const PART_MS = 1200;

const listings = new Map<number, Open>();
let lastListing = 0;

/** Entry numbers in display order: folders first, then by the key, then by name. */
function sorted({ entries: all, view }: Open): Uint32Array {
  const value = (e: SampleEntry) =>
    view.sort === "size" ? (e.size ?? -1) : view.sort === "modified" ? (e.modifiedMs ?? 0) : 0;
  const rows = all.flatMap((entry, id) =>
    entry ? [{ id, folder: entry.kind === "folder", value: value(entry) }] : [],
  );
  const direction = view.descending ? -1 : 1;
  const place = (id: number) => id % byName.length;
  rows.sort(
    (a, b) =>
      Number(b.folder) - Number(a.folder) ||
      (a.value - b.value) * direction ||
      (place(a.id) - place(b.id) || a.id - b.id) * (view.sort === "name" ? direction : 1),
  );
  return Uint32Array.from(rows, (row) => row.id);
}

function send(host: MockHost, listing: number, withEntries: boolean): void {
  const open = listings.get(listing);
  if (!open) throw new HostError({ code: "notFound" });
  const revision = ++open.revision;
  const { entries: all } = open;
  if (withEntries) {
    const written = all.map((entry) => entry ?? { name: "", kind: "other" as const });
    host.frame(encodeEntries(listing, revision, 0, written));
  }
  const { state } = startParams;
  const first = revision === 1;
  if (state === "parts" && first) {
    const order = sorted(open);
    const half = order.subarray(0, order.length / 2);
    host.frame(encodeOrder(listing, revision, all.length, half, false));
    setTimeout(() => {
      if (!open.stopped) host.frame(encodeOrder(listing, 2, all.length, order, true));
    }, PART_MS);
    open.revision = 2;
    return;
  }
  const code = first ? INTERRUPTED[state ?? ""] : undefined;
  const complete = state !== "loading" && !code;
  host.frame(encodeOrder(listing, revision, all.length, sorted(open), complete));
  if (code) setTimeout(() => interrupt(host, listing, code), PART_MS);
}

/** Entries can only be meant while their folder is open. */
export function checkRefs(items: readonly unknown[]): void {
  for (const item of items as ItemRef[]) {
    if (item.kind === "entry" && !listings.has(item.listing)) {
      throw new HostError({ code: "notFound" });
    }
  }
}

/** The entry that an operation is about, when it is in an open folder. */
export function entryOf(item: ItemRef): SampleEntry | null {
  if (item.kind !== "path") return listings.get(item.listing)?.entries[item.entry] ?? null;
  const wanted = item.path.slice(item.path.lastIndexOf("\\") + 1);
  for (const { entries } of listings.values()) {
    const found = entries.find((entry) => entry?.name === wanted);
    if (found) return found;
  }
  return null;
}

/** Name of an item that an operation is about, when it is in an open folder. */
export function takeOut(item: ItemRef): string | null {
  if (item.kind === "path") {
    const wanted = item.path.slice(item.path.lastIndexOf("\\") + 1);
    for (const { entries } of listings.values()) {
      const at = entries.findIndex((entry) => entry?.name === wanted);
      if (at >= 0) entries[at] = null;
    }
    return wanted;
  }
  const open = listings.get(item.listing);
  const { name } = open?.entries[item.entry] ?? {};
  if (open) open.entries[item.entry] = null;
  return name ?? null;
}

/** Gives an item of the folder on screen another name, and returns the one before. */
export function rename(item: ItemRef, name: string): string | null {
  const wanted = item.kind === "path" ? item.path.slice(item.path.lastIndexOf("\\") + 1) : null;
  for (const [listing, { entries }] of listings) {
    const at =
      item.kind === "path"
        ? entries.findIndex((entry) => entry?.name === wanted)
        : item.listing === listing
          ? item.entry
          : -1;
    const entry = entries[at];
    if (!entry) continue;
    entries[at] = { ...entry, name };
    return entry.name;
  }
  return null;
}

export const putIn = (entry: SampleEntry): void => {
  for (const open of listings.values()) open.entries.push(entry);
};

export const showChanges = (host: MockHost): void => {
  for (const listing of listings.keys()) send(host, listing, true);
};

/** What ends the reading, by state. */
const INTERRUPTED: Record<string, ErrorCode> = {
  interrupted: "offline",
  stopped: "cancelled",
  failing: "network",
};

function interrupt(host: MockHost, listing: number, code: ErrorCode): void {
  const loaded = listings.get(listing)?.entries.length ?? 0;
  host.emit("browse.progress", { listing, loaded, total: null, complete: false, error: { code } });
}

const pause = (ms: number) => new Promise((resolve) => setTimeout(resolve, ms));
let failures = startParams.state === "offline" ? 1 : 0;

/**
 * States, given as `state` in the address: `empty`, `loading` (rows are still arriving),
 * `parts` (half of the rows, then all), `interrupted` (an error after some rows, gone after a
 * refresh), `stopped` (the same after the user stopped it), `failing` (the same with an error
 * that has no words of its own here), `opening` (no answer), `slow`, `error`, `offline` (works on the second try), `gone`
 * (refreshing finds the folder deleted), `read-only`, `changing` (refreshing finds one file more, one less).
 */
export default {
  "browse.open": async ({ path, view }, host) => {
    const { state } = startParams;
    if (state === "error") throw new HostError({ code: "accessDenied", path, osCode: 0x80070005 });
    if (failures-- > 0) throw new HostError({ code: "offline", path });
    if (state === "slow") await pause(1000);
    if (state === "opening") await new Promise(() => undefined);
    const isNetwork = path.startsWith("\\\\");
    const isVirtual = path.startsWith("::");
    const listing = ++lastListing;
    listings.set(listing, { revision: 0, entries: entries(), view });
    send(host, listing, true);
    return {
      listing,
      path,
      breadcrumbs: breadcrumbsOf(path),
      capabilities: {
        canWrite: state !== "read-only",
        hasRecycleBin: !isNetwork,
        isNetwork,
        isVirtual,
      },
      cachedAtMs: null,
    };
  },
  "browse.setView": ({ listing, view }, host) => {
    const open = listings.get(listing);
    if (open) open.view = view;
    send(host, listing, false);
    return {};
  },
  "browse.refresh": ({ listing }, host) => {
    const open = listings.get(listing);
    if (startParams.state === "gone") throw new HostError({ code: "notFound" });
    if (open && startParams.state === "changing") {
      open.entries[open.entries.findIndex((entry) => entry?.kind !== "folder")] = null;
      open.entries.push({ name: "新增文件.txt", kind: "text", size: 12 });
    }
    send(host, listing, true);
    return {};
  },
  "browse.itemPaths": ({ items }) => ({
    paths: items.map((item) => {
      if (item.kind === "path") return item.path;
      const name = listings.get(item.listing)?.entries[item.entry]?.name;
      if (!name) throw new HostError({ code: "notFound" });
      return `C:\\Users\\Public\\${name}`;
    }),
  }),
  "browse.stop": ({ listing }, host) => {
    const open = listings.get(listing);
    if (open) open.stopped = true;
    interrupt(host, listing, "cancelled");
    return {};
  },
  "browse.close": ({ listing }) => {
    listings.delete(listing);
    return {};
  },
} satisfies MockHandlers;
