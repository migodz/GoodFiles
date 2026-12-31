// Sample pictures for the gallery and what shows single files. The last of the sample answers in
// the order of the names, so that it can add to those of `search`.
import type { ItemRef, ViewSpec, VisualInfo } from "@goodfiles/contracts";
import { decodeFrame } from "@goodfiles/contracts";
import { encodeEntries, encodeOrder, type SampleEntry } from "@goodfiles/contracts/testing";
import { HostError } from "../../core/bridge";
import type { MockHandlers, MockHost } from "../../core/mock";
import { now, startParams } from "../../core/params";
import folder from "../folder/mock";
import { breadcrumbsOf } from "../folder/path";
import { Selection } from "../folder/selection";
import { useFolder } from "../folder/store";
import search from "../search/mock";
import settings from "../settings/mock";

const files = import.meta.glob<string>("../../../../../docs/design/assets/samples/*.jpg", {
  query: "?url",
  import: "default",
  eager: true,
});

/** Name of the file, of the sample picture, its size, and the day in October. */
const PICTURES: readonly [name: string, picture: string, width: number, height: number][] = [
  ["湖湾倒影", "lake", 1400, 933],
  ["吊桥", "bridge", 1050, 1400],
  ["浅滩远山", "flats", 900, 563],
  ["峡湾日出", "dawn", 1400, 786],
  ["林间晨光", "beam", 900, 600],
  ["山间薄雾", "mist", 900, 600],
  ["石峰", "peak", 1400, 933],
  ["夕照孤树", "tree", 900, 692],
  ["湖面晚霞", "sunset", 900, 505],
  ["群山暮色", "ridge", 900, 600],
  ["木舟", "boats", 720, 900],
  ["雪峰", "snow", 900, 600],
  ["海岸岩石", "sea", 900, 600],
  ["秋林公路", "road", 648, 900],
  ["雪山湖泊", "fjord", 1400, 875],
  ["虞美人", "poppy", 900, 643],
  ["港口黄昏", "harbor", 900, 505],
  ["雏菊", "daisy", 900, 900],
  ["湖心小岛", "island", 900, 563],
  ["海蚀洞", "cave", 900, 643],
  ["翠鸟", "bird", 900, 692],
  ["山谷", "valley", 900, 600],
  ["田野", "field", 900, 563],
  ["风车", "windmill", 900, 643],
];

const NONE = { url: null, width: 0, height: 0, durationMs: null, approximate: false };

function pictureNamed(picture: string): VisualInfo {
  const [, , width = 0, height = 0] = PICTURES.find((each) => each[1] === picture) ?? [];
  const url = Object.entries(files).find(([path]) => path.endsWith(`/${picture}.jpg`))?.[1] ?? null;
  return { url, width, height, durationMs: null, approximate: false };
}

/** What files of other kinds show, by a part of their name. */
const COVERS: readonly [part: string, picture: string][] = [
  ["画册版式", "lake"],
  ["封面设计", "road"],
  ["封面备选", "bridge"],
  ["花絮剪辑", "beam"],
];

const params = new URLSearchParams(globalThis.location?.search ?? "");
/** Of the sample folder with pictures. */
const PLACE = /\\样片$/;
/** Listings of this file have numbers of their own. */
let lastListing = 1_000_000;
const listings = new Map<number, { entries: SampleEntry[]; view: ViewSpec; revision: number }>();
/** Names in every other listing, as the page received them. */
const names = new Map<number, string[]>();

const DAY = 86_400_000;
const entries = (): SampleEntry[] =>
  Array.from({ length: startParams.rows || 86 }, (_, i) => {
    const [name = ""] = PICTURES[i % PICTURES.length] ?? [];
    const round = Math.floor(i / PICTURES.length);
    return {
      name: `${name}${round > 0 ? ` ${round + 1}` : ""}.jpg`,
      kind: "image",
      size: Math.round((9 + ((i * 7) % 11)) * 1024 * 1024),
      modifiedMs: now().getTime() - (i % 60) * DAY,
    };
  });

function send(host: MockHost, listing: number): void {
  const open = listings.get(listing);
  if (!open) throw new HostError({ code: "notFound" });
  const { entries: all, view } = open;
  open.revision += 1;
  const value = (id: number) =>
    view.sort === "size"
      ? (all[id]?.size ?? 0)
      : view.sort === "modified"
        ? -(all[id]?.modifiedMs ?? 0)
        : id;
  const order = Uint32Array.from(all.keys()).sort((a, b) => value(a) - value(b) || a - b);
  if (view.descending) order.reverse();
  host.frame(encodeEntries(listing, open.revision, 0, all));
  host.frame(encodeOrder(listing, open.revision, all.length, order, true));
}

/** Listens to what the sample folder sends, to know which file an entry number stands for. */
const heard = (host: MockHost): MockHost => ({
  ...host,
  frame(bytes) {
    const frame = decodeFrame(bytes);
    if (frame.type === "entries") {
      const { nameOffset, names: text } = frame;
      const all = Array.from({ length: frame.count }, (_, i) =>
        String.fromCharCode(...text.subarray(nameOffset[i], nameOffset[i + 1])),
      );
      names.set(frame.listing, all);
    }
    host.frame(bytes);
  },
});

function visualOf(item: ItemRef): VisualInfo {
  if (item.kind !== "entry") return NONE;
  if (listings.has(item.listing)) {
    if (startParams.state === "broken" && item.entry % 4 === 1) {
      return { ...NONE, url: "/broken.jpg" };
    }
    if (startParams.state === "broken" && item.entry % 7 === 2) return NONE;
    return pictureNamed(PICTURES[item.entry % PICTURES.length]?.[1] ?? "");
  }
  const name = names.get(item.listing)?.[item.entry] ?? "";
  const cover = COVERS.find(([part]) => name.startsWith(part));
  return cover ? pictureNamed(cover[1]) : NONE;
}

const pause = (ms: number) => new Promise((resolve) => setTimeout(resolve, ms));

/** Rows given as `selected` in the address, for example `2,5`. */
const chosen = params.get("selected")?.split(",").map(Number) ?? [];
if (chosen.length > 0) {
  const stop = useFolder.subscribe(({ listing }) => {
    if (!listing || listing.rows === 0) return;
    stop();
    const ids = chosen.flatMap((row) => listing.idAt(row) ?? []);
    useFolder.setState({ selection: Selection.of(ids), current: chosen[0] ?? 0 });
  });
}

/**
 * In the address: `view` is a value of `folder.defaultView`, `arrangement` one of
 * `gallery.arrangement` and `size` one of `gallery.size`. The folder `样片` has as many pictures as
 * `rows` says. States: `broken` (some cannot be shown), `sizes-slow` (each answer takes a
 * while), `sizes-fail`.
 */
export default {
  "settings.get": () => {
    const stored = settings["settings.get"]();
    const own = {
      "folder.defaultView": params.get("view"),
      "gallery.arrangement": params.get("arrangement"),
      "gallery.size": params.has("size") ? Number(params.get("size")) : null,
    };
    const given = Object.entries(own).filter(([, value]) => value !== null);
    return { values: { ...stored.values, ...Object.fromEntries(given) } };
  },
  "browse.open": (asked, host) => {
    const { path, view } = asked;
    if (!PLACE.test(path)) return folder["browse.open"](asked, heard(host));
    const listing = ++lastListing;
    listings.set(listing, { entries: entries(), view, revision: 0 });
    send(host, listing);
    const capabilities = { canWrite: true, hasRecycleBin: true, isNetwork: false };
    return { listing, path, breadcrumbs: breadcrumbsOf(path), capabilities, cachedAtMs: null };
  },
  "browse.setView": (asked, host) => {
    const open = listings.get(asked.listing);
    if (!open) return folder["browse.setView"](asked, heard(host));
    open.view = asked.view;
    send(host, asked.listing);
    return {};
  },
  "browse.refresh": (asked, host) => {
    if (!listings.has(asked.listing)) return folder["browse.refresh"](asked, heard(host));
    send(host, asked.listing);
    return {};
  },
  "browse.close": (asked) => {
    names.delete(asked.listing);
    return listings.delete(asked.listing) ? {} : folder["browse.close"](asked);
  },
  "media.visuals": async (asked) => {
    if (asked.items.some((item) => item.kind === "path")) {
      return search["media.visuals"](asked);
    }
    const { state } = startParams;
    if (state === "sizes-slow") await pause(400);
    if (state === "sizes-fail") throw new HostError({ code: "internal" });
    return { items: asked.items.map(visualOf) };
  },
} satisfies MockHandlers;
