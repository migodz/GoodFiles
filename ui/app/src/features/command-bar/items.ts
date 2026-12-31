// What the list shows, and in which order.
import type {
  Excerpt,
  FileKind,
  MatchMethod,
  SearchHit,
  TextMatch,
  TextRange,
} from "@goodfiles/contracts";
import type { Icon } from "@phosphor-icons/react";

/** For the field, which tells screen readers where in the list it is. */
export const LIST_ID = "command-bar-list";
export const optionId = (index: number) => `command-bar-option-${index}`;

interface Base {
  /** Stays the same while the results change. */
  key: string;
}

export interface CommandItem extends Base {
  kind: "command";
  id: string;
  icon: Icon | undefined;
  title: string;
  /** Message that says what the command belongs to. */
  source: string;
  shortcut: string | undefined;
  highlights: readonly TextRange[];
}

export interface SettingItem extends Base {
  kind: "setting";
  section: string;
  /** `null` for the page itself. */
  entry: string | null;
  icon: Icon;
  title: string;
  /** Name of the page that it is on, `null` for the page itself. */
  page: string | null;
  highlights: readonly TextRange[];
}

export interface FileItem extends Base {
  kind: "file";
  path: string;
  name: string;
  type: FileKind;
  size: number | null;
  modifiedMs: number | null;
  /** `null` when nothing was searched for. */
  method: MatchMethod | null;
  highlights: readonly TextRange[];
  /** The passage that was found, when the contents were searched. */
  excerpt: Excerpt | null;
}

export interface HistoryItem extends Base {
  kind: "history";
  text: string;
}

/** Another way to search, when nothing was found. */
export interface ActionItem extends Base {
  kind: "action";
  id: "searchAll" | "searchContents" | "resume" | "rebuild";
  icon: Icon;
  shortcut: string | undefined;
}

export type Item = CommandItem | SettingItem | FileItem | HistoryItem | ActionItem;

export type GroupId =
  | "best"
  | "pinyin"
  | "fuzzy"
  | "files"
  | "contents"
  | "commands"
  | "settings"
  | "history"
  | "recent"
  | "goTo"
  | "actions";

export interface Group {
  id: GroupId;
  items: readonly Item[];
}

/** Best first, as in the contract. */
const METHODS: readonly MatchMethod[] = [
  "exact",
  "prefix",
  "substring",
  "pinyinFull",
  "pinyinInitials",
  "pinyinMixed",
  "wordInitials",
  "similarSound",
  "fuzzy",
  "content",
];

/** So many commands, and so many settings, are shown. More than that is no longer an answer. */
const OTHERS = 20;

const BY_SOUND: ReadonlySet<MatchMethod | null> = new Set([
  "pinyinFull",
  "pinyinInitials",
  "pinyinMixed",
  "similarSound",
]);

/** Something with a name that is not a file, and can be found by it. */
export type Candidate = { text: string; hidden?: boolean } & (
  | Omit<CommandItem, "highlights">
  | Omit<SettingItem, "highlights">
);

/** A command or setting that was found, with how well. */
export interface Found {
  item: CommandItem | SettingItem;
  score: Score;
}

/** Length of a name without its extension. */
export function stemLength(name: string, type: FileKind): number {
  if (type === "folder") return name.length;
  const dot = name.lastIndexOf(".");
  return dot > 0 && dot < name.length - 1 ? dot : name.length;
}

/** How good a match is, across all kinds. */
interface Score {
  /** Position in `METHODS`. */
  rank: number;
  /** Part of the name that was matched, from 0 to 1. */
  coverage: number;
}

/** `length` is that of the name without its extension: people look for names. */
function scoreOf(method: MatchMethod, highlights: readonly TextRange[], length: number): Score {
  const matched = highlights.reduce(
    (sum, { start, end }) => sum + Math.max(Math.min(end, length) - start, 0),
    0,
  );
  const rank = METHODS.indexOf(matched > 0 || method === "content" ? method : "fuzzy");
  return { rank, coverage: matched / Math.max(length, 1) };
}

const BY_EXPLANATION: Score = { rank: METHODS.length, coverage: 0 };
const NOTHING: Score = { rank: METHODS.length + 1, coverage: 0 };

/**
 * Below zero when `a` is the better match. What was typed in full, in whatever way, is better
 * than a part of a longer name.
 */
const compare = (a: Score, b: Score): number =>
  Number(b.coverage === 1) - Number(a.coverage === 1) || a.rank - b.rank || b.coverage - a.coverage;

/** The candidates that were found, best first. What is found by its explanation comes last. */
export function foundIn(
  candidates: readonly Candidate[],
  matches: readonly TextMatch[],
): readonly Found[] {
  const byName: Found[] = [];
  const byExplanation: Found[] = [];
  for (const { candidate, method, highlights } of matches) {
    const match = candidates[candidate];
    if (!match) continue;
    const { text, hidden, ...item } = match;
    if (hidden) {
      byExplanation.push({ item: { ...item, highlights: [] }, score: BY_EXPLANATION });
    } else {
      const score = scoreOf(method, highlights, text.length);
      byName.push({ item: { ...item, highlights }, score });
    }
  }
  const seen = new Set<string>();
  return [...byName, ...byExplanation].filter(({ item }) => {
    if (seen.has(item.key)) return false;
    seen.add(item.key);
    return true;
  });
}

export const fileItem = (hit: SearchHit): FileItem => ({
  kind: "file",
  key: `file:${hit.path}`,
  path: hit.path,
  name: hit.name,
  type: hit.kind,
  size: hit.size,
  modifiedMs: hit.modifiedMs,
  method: hit.method,
  highlights: hit.highlights,
  excerpt: hit.excerpt,
});

/** In the order in which they came. */
export const filesOnly = (id: "files" | "contents", hits: readonly SearchHit[]): Group[] =>
  hits.length > 0 ? [{ id, items: hits.map(fileItem) }] : [];

/**
 * Puts the best match of all kinds at the top. Its kind comes first, then the others. Files are
 * told apart by how they were found only when one of them leads.
 */
export function groupResults(hits: readonly SearchHit[], found: readonly Found[]): Group[] {
  const files = hits.map(fileItem);
  const [firstFile] = hits;
  const kindOf = (kind: "command" | "setting") => found.filter(({ item }) => item.kind === kind);
  const others = [
    { id: "commands" as const, found: kindOf("command") },
    { id: "settings" as const, found: kindOf("setting") },
  ].filter((group) => group.found.length > 0);
  const best = (group: { found: readonly Found[] } | undefined) =>
    group?.found[0]?.score ?? NOTHING;
  others.sort((a, b) => compare(best(a), best(b)));

  const fileLeads =
    firstFile !== undefined &&
    compare(
      scoreOf(firstFile.method, firstFile.highlights, stemLength(firstFile.name, firstFile.kind)),
      best(others[0]),
    ) < 0;
  const rest = files.slice(1);
  const fileGroups: Group[] = fileLeads
    ? [
        { id: "best", items: files.slice(0, 1) },
        { id: "pinyin", items: rest.filter(({ method }) => BY_SOUND.has(method)) },
        { id: "fuzzy", items: rest.filter(({ method }) => !BY_SOUND.has(method)) },
      ]
    : [{ id: "files", items: files }];
  const otherGroups = others.map(({ id, found: items }) => ({
    id,
    items: items.slice(0, OTHERS).map(({ item }) => item),
  }));
  return (fileLeads ? [...fileGroups, ...otherGroups] : [...otherGroups, ...fileGroups]).filter(
    ({ items }) => items.length > 0,
  );
}
