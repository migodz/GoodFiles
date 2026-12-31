// What a command of AI reads, and whether the user has to be asked for it. Only decides; asking
// and sending is in `ask.ts`, and the host checks everything again.
import type { AiRequest, AiStatus, ReadCategory } from "@goodfiles/contracts";
import type { MessageValues, Translator } from "@goodfiles/i18n";
import { serviceName } from "./service";

export type Permission = "allow" | "ask" | "deny";
export type Permissions = Readonly<Record<ReadCategory, Permission>>;

/** In the order in which they are named. */
export const categories = ["names", "contents", "images"] as const satisfies ReadCategory[];

/** The settings with the permissions. */
export const settingOf = {
  names: "ai.readNames",
  contents: "ai.readContents",
  images: "ai.readImages",
} as const satisfies Record<ReadCategory, string>;

/** What was selected for a command. `files` are those that are no pictures. */
export interface Items {
  images?: number;
  files?: number;
  /** Of these only the names are read. */
  folders?: number;
}

export interface Needs {
  /** The command does not work without them. */
  required: readonly ReadCategory[];
  /** Read where that is not forbidden. */
  optional: readonly ReadCategory[];
}

/** `items` is `null` while nobody knows them, as for a folder that is not open. */
export function needsOf(kind: AiRequest["kind"], items: Items | null): Needs {
  const isPicture = (items?.images ?? 0) > 0;
  switch (kind) {
    case "interpret":
      return { required: [], optional: [] };
    case "summarise":
    case "translate":
    case "extractTables":
    case "transcribe":
      return { required: ["names", "contents"], optional: [] };
    case "findSimilar":
      return isPicture
        ? { required: ["names", "images"], optional: [] }
        : { required: ["names"], optional: ["contents"] };
    default: {
      const found = kind === "find" ? null : items;
      const optional: ReadCategory[] = [];
      if (!found || found.files) optional.push("contents");
      if (!found || found.images) optional.push("images");
      return { required: ["names"], optional };
    }
  }
}

/** The first category that a command cannot go without and must not read. */
export const deniedOf = ({ required }: Needs, permissions: Permissions): ReadCategory | null =>
  categories.find((each) => required.includes(each) && permissions[each] === "deny") ?? null;

/** Everything that a command reads. */
export const usedBy = ({ required, optional }: Needs, permissions: Permissions): ReadCategory[] =>
  categories.filter(
    (each) => (required.includes(each) || optional.includes(each)) && permissions[each] !== "deny",
  );

/** What was allowed once. It counts as long as nothing of it changes. */
export interface Grant {
  subject: string;
  service: string;
  /** Everything that the command reads, also what the settings allow. */
  used: readonly ReadCategory[];
  /** What the user was asked for. */
  asked: readonly ReadCategory[];
}

/** What is processed, no matter with which command, instruction, conditions or language. */
export function subjectOf(request: AiRequest): string {
  const items = "items" in request ? request.items : "item" in request ? [request.item] : [];
  return JSON.stringify([
    "folder" in request ? request.folder : null,
    "within" in request ? request.within : null,
    items.map((item) => JSON.stringify(item)).toSorted(),
  ]);
}

const originOf = (address: string): string =>
  URL.canParse(address) ? new URL(address).origin : address;

/** Whether two setups send to the same service: neither the provider nor the server differs. */
export const sameService = (
  a: { provider: string; baseUrl: string },
  b: { provider: string; baseUrl: string },
): boolean => a.provider === b.provider && originOf(a.baseUrl) === originOf(b.baseUrl);

/** Who receives the data, for comparing. */
export const receiverOf = ({ place, cloud }: AiStatus): string =>
  place === "cloud" && cloud ? `${cloud.provider} ${originOf(cloud.baseUrl)}` : "local";

/** Whether what was allowed once is enough for another request. */
export const covers = (grant: Grant, wanted: Grant): boolean =>
  grant.subject === wanted.subject &&
  grant.service === wanted.service &&
  grant.used.length === wanted.used.length &&
  wanted.used.every((each) => grant.used.includes(each)) &&
  wanted.asked.every((each) => grant.asked.includes(each));

export interface Line {
  text: string;
  values?: MessageValues;
}

export interface QuestionText {
  title: Line;
  /** Everything that is asked for, when that is more than the title can say. */
  scope: readonly ReadCategory[];
  lines: readonly Line[];
}

/** How many of the items a question about these categories is about. */
function countOf(asked: readonly ReadCategory[], items: Items): number {
  const { images = 0, files = 0, folders = 0 } = items;
  if (asked.includes("names")) return images + files + folders;
  return (asked.includes("contents") ? files : 0) + (asked.includes("images") ? images : 0);
}

const names = {
  names: "ai.readNames.title",
  contents: "ai.readContents.title",
  images: "ai.readImages.title",
};

/** `File names and properties, file content and image content`. */
export function listOf(asked: readonly ReadCategory[], { t, locale }: Translator): string {
  const inText = (each: ReadCategory) => {
    const name = t(names[each]);
    return locale === "en" ? name.charAt(0).toLowerCase() + name.slice(1) : name;
  };
  const [last = "", ...before] = asked.map(inText).reverse();
  const [previous, ...rest] = before;
  if (previous === undefined) return last;
  const end = t("ai.listEnd", { first: previous, last });
  return rest.reduce((all, first) => t("ai.listMiddle", { first, rest: all }), end);
}

/** The question whether `asked` may be read. */
export function questionOf(
  kind: AiRequest["kind"],
  asked: readonly ReadCategory[],
  items: Items | null,
  { place, cloud, providers }: AiStatus,
): QuestionText {
  const searches = kind === "find" || kind === "findSimilar";
  const [only = "names", ...more] = asked;
  const known = !searches && items !== null;
  const title = `ai.consent.${more.length > 0 ? "mixed" : only}${known ? "" : "Any"}`;
  const service = place === "cloud" && cloud ? serviceName(cloud, providers) : null;
  return {
    title: known ? { text: title, values: { count: countOf(asked, items) } } : { text: title },
    scope: more.length > 0 ? asked : [],
    lines: [
      ...(searches ? [{ text: "ai.consent.searchScope" }] : []),
      service === null
        ? { text: "ai.consent.local" }
        : { text: "ai.consent.cloud", values: { provider: service } },
    ],
  };
}
