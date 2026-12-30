import type {
  FileKind,
  ItemDetails,
  ItemRecord,
  Tag,
  TagColor,
  TaggedItem,
  TagUse,
} from "@goodfiles/contracts";
import { HostError } from "../../core/bridge";
import type { MockHandlers, MockHost } from "../../core/mock";
import { now, startParams } from "../../core/params";
import { useTags } from "../../core/tags";
import { samplePictures } from "../operations/mock-pictures";
import { askToMerge } from "./merge-dialog";
import { nothingUsed } from "./names";
import { askForNewTag } from "./new-tag-dialog";

type Item = [path: string, kind: FileKind, daysAgo: number, picture?: string];
interface Sample {
  id: string;
  name: string;
  color: TagColor;
  items: number;
  folders: number;
  mainFolders: string[];
  latest: Item[];
}

const state = startParams.state ?? "";
/** When the window opens, and when the page does. */
let fails = 2;
const ALBUM = "D:\\工作\\秋季画册项目";
const MORE = "D:\\工作\\参考资料";
const SAMPLES: Sample[] = [
  {
    id: "review",
    name: "待审核",
    color: "amber",
    items: 15,
    folders: 7,
    mainFolders: [`${ALBUM}\\版式设计`, "D:\\工作\\客户交付"],
    latest: [
      [`${ALBUM}\\版式设计\\章节页_林海.psd`, "design", 1, "mist"],
      [`${ALBUM}\\画册版式 V3.pdf`, "pdf", 2],
      [`${ALBUM}\\封面备选.png`, "image", 2, "road"],
    ],
  },
  {
    id: "final",
    name: "已定稿",
    color: "green",
    items: 32,
    folders: 5,
    mainFolders: [ALBUM, `${ALBUM}\\样片`],
    latest: [
      [`${ALBUM}\\样片\\定稿_01.jpg`, "image", 2, "fjord"],
      [`${ALBUM}\\样片\\定稿_02.jpg`, "image", 3, "peak"],
      [`${ALBUM}\\样片\\定稿_03.jpg`, "image", 3, "dawn"],
    ],
  },
  {
    id: "print",
    name: "印刷",
    color: "rose",
    items: 9,
    folders: 2,
    mainFolders: [ALBUM, MORE],
    latest: [
      [`${ALBUM}\\印刷_封面.jpg`, "image", 4, "sunset"],
      [`${ALBUM}\\印刷_扉页.jpg`, "image", 4, "beam"],
      [`${MORE}\\印刷_色样.jpg`, "image", 6, "bridge"],
    ],
  },
  {
    id: "important",
    name: "重要",
    color: "violet",
    items: 6,
    folders: 2,
    mainFolders: [`${ALBUM}\\合同与报价`, "D:\\工作\\会议"],
    latest: [
      [`${ALBUM}\\合同与报价\\报价附图.jpg`, "image", 5, "island"],
      [`${ALBUM}\\合同与报价\\场地附图.jpg`, "image", 5, "snow"],
      ["D:\\工作\\会议\\白板.jpg", "image", 8, "tree"],
    ],
  },
  {
    id: "reference",
    name: "参考",
    color: "blue",
    items: 41,
    folders: 2,
    mainFolders: [MORE, "D:\\工作\\品牌规范"],
    latest: [
      [`${MORE}\\参考_田野.jpg`, "image", 7, "field"],
      [`${MORE}\\参考_风车.jpg`, "image", 7, "windmill"],
      [`${MORE}\\参考_花.jpg`, "image", 9, "poppy"],
    ],
  },
  {
    id: "archived",
    name: "已归档",
    color: "gray",
    items: 28,
    folders: 1,
    mainFolders: ["D:\\工作\\归档"],
    latest: [
      ["D:\\工作\\归档\\旧版_01.jpg", "image", 12, "valley"],
      ["D:\\工作\\归档\\旧版_02.jpg", "image", 12, "ridge"],
      ["D:\\工作\\归档\\旧版_03.jpg", "image", 15, "flats"],
    ],
  },
  {
    id: "again",
    name: "待补拍",
    color: "rose",
    items: 0,
    folders: 0,
    mainFolders: [],
    latest: [],
  },
];

for (const [path, , , picture] of SAMPLES.flatMap(({ latest }) => latest)) {
  if (picture) samplePictures.push([path.slice(path.lastIndexOf("\\") + 1), picture]);
}

/** Every item of the first tag: name, folder, kind, size, days ago and picture. */
type File = [
  name: string,
  folder: string,
  kind: FileKind,
  size: number,
  ago: number,
  look?: string,
];
const MB = 1024 ** 2;
const NAS = "\\\\studio-nas\\projects\\客户交付";
const FILES: File[] = [
  ["画册版式 V3.pdf", ALBUM, "pdf", 24.6 * MB, 2],
  ["封面备选.png", ALBUM, "image", 8.4 * MB, 3],
  ["章节页_湖湾.psd", `${ALBUM}\\版式设计`, "design", 192 * MB, 4, "fjord"],
  ["章节页_林海.psd", `${ALBUM}\\版式设计`, "design", 186 * MB, 5],
  ["章节页_雪山.psd", `${ALBUM}\\版式设计`, "design", 178 * MB, 6, "peak"],
  ["计划书_V2.docx", `${ALBUM}\\归档`, "document", 1.1 * MB, 7],
  ["画册样章.pdf", "D:\\工作\\春季画册项目", "pdf", 18.2 * MB, 8, "poppy"],
  ["跨页_田野.psd", "D:\\工作\\春季画册项目", "design", 164 * MB, 9, "field"],
  ["展览海报.png", "D:\\工作\\展览", "image", 12.6 * MB, 10, "sunset"],
  ["布展清单.xlsx", "D:\\工作\\展览", "spreadsheet", 42 * 1024, 11],
  ["交付样张_01.pdf", NAS, "pdf", 9.8 * MB, 12, "harbor"],
  ["交付样张_02.pdf", NAS, "pdf", 9.6 * MB, 13, "ridge"],
  ["交付样张_03.pdf", NAS, "pdf", 9.7 * MB, 14, "dawn"],
  ["木船.jpg", "C:\\用户\\下载", "image", 5.8 * MB, 15, "boats"],
  ["拍摄脚本_扫描件.pdf", "C:\\用户\\下载", "pdf", 6.2 * MB, 16],
];
for (const [name, , , , , look] of FILES) if (look) samplePictures.push([name, look]);

const daysAgo = (days: number): number => {
  const date = new Date(now());
  date.setDate(date.getDate() - days);
  return date.setHours(18, 30, 0, 0);
};
const detailsOf = (path: string): ItemDetails => {
  const own = FILES.findIndex(([name, folder]) => path.endsWith(`${folder}\\${name}`));
  const [, folder, kind, size, days] = FILES[own] ?? ["", "", "other" as const, 0, 0];
  if (state === "tag-away" && folder === NAS) {
    return { path, kind, state: "offline", size: null, modifiedMs: null };
  }
  return { path, kind, state: "present", size: Math.round(size), modifiedMs: daysAgo(days) };
};

const recordOf = (path: string, tags: string[]): ItemRecord => {
  return { path, folder: detailsOf(path).kind === "folder", tags, note: null, view: null };
};

const itemOf = ([path, kind, ago]: Item): TaggedItem => {
  return { path, kind, taggedMs: daysAgo(ago) };
};

const samples = { "tags-empty": 0, "tags-single": 1 }[state] ?? SAMPLES.length;

interface Library {
  tags: readonly Tag[];
  uses: ReadonlyMap<string, TagUse>;
  /** Tags by path. */
  items: ReadonlyMap<string, readonly string[]>;
}

let library: Library = {
  tags: SAMPLES.slice(0, samples).map(({ id, name, color }, i) => ({
    id,
    name,
    color,
    sidebar: i < 3,
  })),
  uses: new Map(
    SAMPLES.map(({ id, items, folders, mainFolders, latest }) => [
      id,
      { tag: id, items, folders, mainFolders, latest: latest.map(itemOf) },
    ]),
  ),
  items: new Map(),
};

const isReviewed = (path: string) =>
  FILES.some(([name, folder]) => path === `${folder}\\${name}`) || path.endsWith("画册版式 V3.pdf");

/** The sample folder is shown at any path, so its file is known by the name. */
const tagsOf = (path: string): readonly string[] =>
  library.items.get(path) ?? (isReviewed(path) ? ["review"] : []);

const useOf = (tag: string): TagUse => library.uses.get(tag) ?? nothingUsed(tag);

const views = new Map<string, unknown>();

/** In 1,000 folders. */
const MANY = Array.from({ length: startParams.rows || 10_000 }, (_, i) => {
  const [name, folder] = FILES[i % FILES.length] as File;
  return `D:\\${Math.floor(i / 10)}\\${folder}\\${name}`;
});

/** What was there before each change. */
const before = new Map<string, Library>();

function change(host: MockHost, next: Library) {
  if (startParams.state === "disk-full") throw new HostError({ code: "diskFull" });
  const id = String(before.size + 1);
  before.set(id, library);
  library = next;
  report(host);
  return { change: id };
}

const report = (host: MockHost): void =>
  host.emit("library.changed", {
    tags: true,
    favorites: false,
    recent: false,
    searches: false,
    paths: [],
    more: false,
  });

if (state === "tags-new" || state === "tags-merge") {
  const stop = useTags.subscribe(({ tags, loaded }) => {
    const [tag] = tags;
    if (!loaded || !tag) return;
    stop();
    // After the counts of the page.
    setTimeout(() => void (state === "tags-new" ? askForNewTag() : askToMerge(tag)), 100);
  });
}

export default {
  /** Fails until the page asks a second time in the state `tags-failed`. */
  "library.tags": () => {
    if (state === "tags-failed" && fails-- > 0) throw new HostError({ code: "internal" });
    return { tags: [...library.tags] };
  },
  "library.tagUses": () => ({ tags: library.tags.map(({ id }) => useOf(id)) }),
  "library.setTags": ({ tags }, host) => {
    const others = library.tags.filter(({ id }) => !tags.some((tag) => tag.id === id));
    return change(host, { ...library, tags: [...tags, ...others] });
  },
  "library.deleteTag": ({ tag }, host) =>
    change(host, { ...library, tags: library.tags.filter(({ id }) => id !== tag) }),
  "library.mergeTags": ({ from, into }, host) => {
    const [a, b] = [useOf(from), useOf(into)];
    const latest = [...a.latest, ...b.latest].sort((x, y) => y.taggedMs - x.taggedMs);
    const use: TagUse = {
      tag: into,
      items: a.items + b.items,
      folders: a.folders + b.folders,
      mainFolders: [...b.mainFolders, ...a.mainFolders].slice(0, 2),
      latest: latest.slice(0, 3),
    };
    return change(host, {
      ...library,
      tags: library.tags.filter(({ id }) => id !== from),
      uses: new Map(library.uses).set(into, use),
    });
  },
  "browse.itemDetails": ({ paths }) => ({ items: paths.map(detailsOf) }),
  "library.tagged": ({ tag }) => {
    const all = state === "tag-many" ? MANY : FILES.map(([name, folder]) => `${folder}\\${name}`);
    const paths = new Set(tag === "review" ? all : []);
    for (const path of library.items.keys()) paths.delete(path);
    for (const [path, tags] of library.items) if (tags.includes(tag)) paths.add(path);
    const items = [...paths].map((path) => recordOf(path, [tag]));
    return { items, view: views.get(tag) ?? null };
  },
  "library.setTagView": ({ tag, view }) => {
    views.set(tag, view);
    return {};
  },
  "library.records": ({ paths }) => ({
    items: paths.flatMap((path) => {
      const tags = [...tagsOf(path)];
      return tags.length > 0 ? [recordOf(path, tags)] : [];
    }),
  }),
  "library.assignTags": ({ paths, add, remove }, host) => {
    const items = new Map(library.items);
    for (const path of paths) {
      const kept = tagsOf(path).filter((id) => !remove.includes(id));
      items.set(path, [...new Set([...kept, ...add])]);
    }
    return change(host, { ...library, items });
  },
  "library.revertTags": ({ change: id }, host) => {
    const old = before.get(id);
    if (!old) throw new HostError({ code: "notFound" });
    library = old;
    report(host);
    return {};
  },
} satisfies MockHandlers;
