// New names from rules. Pure and quick, because it runs with every key for every row on screen.
import { extensionStart, type NameProblem, nameProblem } from "../operations/names";

export type End = "start" | "end";
export type DateFormat = "20261018" | "2026-10-18" | "261018";
export type Case = "lower" | "upper" | "capitalize";

export type RuleSpec =
  | { kind: "replace"; find: string; replacement: string }
  | { kind: "text"; text: string; at: End }
  | { kind: "date"; format: DateFormat; at: End }
  | { kind: "number"; start: number; digits: number; at: End }
  | { kind: "case"; part: "name"; to: Case }
  | { kind: "case"; part: "extension"; to: Exclude<Case, "capitalize"> }
  | { kind: "remove"; at: End; count: number };
export type RuleKind = RuleSpec["kind"];
export type Rule = RuleSpec & { id: number };

export interface Source {
  name: string;
  isFolder: boolean;
  /** Date for the rule that adds one, `null` when it is not known. */
  dateMs: number | null;
}

/** Part of a new name. `rule` is the one that made it, `null` for what was there before. */
export interface Piece {
  text: string;
  rule: number | null;
}

export interface NewName {
  text: string;
  /** Length of the part before the extension. */
  stem: number;
  /** Together they are the whole name. None contains the beginning of the extension. */
  pieces: readonly Piece[];
}

/** Applies the rules one after the other. `index` counts the chosen items from 0. */
export function renamed(source: Source, rules: readonly Rule[], index: number): NewName {
  const at = extensionStart(source.name, source.isFolder);
  let stem = plain(source.name.slice(0, at));
  let extension = plain(source.name.slice(at));
  for (const rule of rules) {
    if (rule.kind === "case" && rule.part === "extension") {
      extension = changeExtension(extension, rule);
    } else {
      stem = tidy(change(stem, rule, source, index));
    }
  }
  const pieces = [...stem, ...extension];
  return { text: textOf(pieces), stem: textOf(stem).length, pieces };
}

type Pieces = readonly Piece[];

const plain = (text: string): Pieces => (text ? [{ text, rule: null }] : []);
const textOf = (pieces: Pieces) => pieces.map(({ text }) => text).join("");
const tidy = (pieces: Pieces) => pieces.filter(({ text }) => text !== "");

function change(stem: Pieces, rule: Rule, source: Source, index: number): Pieces {
  switch (rule.kind) {
    case "replace":
      return replace(stem, rule);
    case "text":
      return add(stem, rule, rule.text);
    case "date":
      return source.dateMs === null
        ? stem
        : add(stem, rule, dateText(source.dateMs, rule.format), "_");
    case "number":
      return add(stem, rule, String(rule.start + index).padStart(rule.digits, "0"), "_");
    case "remove":
      return remove(stem, rule);
    case "case":
      return changeWords(stem, rule);
  }
}

function add(stem: Pieces, rule: { id: number; at: End }, added: string, joint = ""): Pieces {
  // Nothing to join when other rules have removed the whole name.
  const between = stem.length > 0 ? joint : "";
  return rule.at === "start"
    ? [{ text: added + between, rule: rule.id }, ...stem]
    : [...stem, { text: between + added, rule: rule.id }];
}

/** The part of the pieces between two positions of their text. */
function cut(pieces: Pieces, from: number, to: number): Piece[] {
  const parts: Piece[] = [];
  let start = 0;
  for (const { text, rule } of pieces) {
    const part = text.slice(Math.max(0, from - start), Math.max(0, to - start));
    if (part) parts.push({ text: part, rule });
    start += text.length;
  }
  return parts;
}

/** Replaces each match by what `made` returns; `null` leaves it as it is. */
function replaceMatches(
  pieces: Pieces,
  pattern: RegExp,
  rule: number,
  made: (match: string) => string,
): Pieces {
  const text = textOf(pieces);
  const parts: Piece[] = [];
  let end = 0;
  for (const { 0: match, index } of text.matchAll(pattern)) {
    const next = made(match);
    if (next === match) continue;
    parts.push(...cut(pieces, end, index), { text: next, rule });
    end = index + match.length;
  }
  return parts.length === 0 ? pieces : [...parts, ...cut(pieces, end, text.length)];
}

/** The last text that was looked for: it is the same for all rows. */
let known: { find: string; pattern: RegExp } | null = null;

function patternOf(find: string): RegExp {
  if (known?.find !== find) {
    known = { find, pattern: new RegExp(find.replace(/[\\^$.*+?()[\]{}|/]/g, "\\$&"), "giu") };
  }
  return known.pattern;
}

const replace = (stem: Pieces, rule: Extract<Rule, { kind: "replace" }>): Pieces =>
  rule.find === ""
    ? stem
    : replaceMatches(stem, patternOf(rule.find), rule.id, () => rule.replacement);

/** An apostrophe within a word belongs to it, as in `don't`. */
const WORD = /[\p{L}\p{M}\p{N}]+(?:['’][\p{L}\p{M}\p{N}]+)*/gu;

const changeWords = (stem: Pieces, rule: Rule & { to: Case }): Pieces =>
  replaceMatches(stem, WORD, rule.id, (word) => inCase(word, rule.to));

function inCase(text: string, to: Case): string {
  if (to === "lower") return text.toLowerCase();
  if (to === "upper") return text.toUpperCase();
  const [first = ""] = text;
  return first.toUpperCase() + text.slice(first.length).toLowerCase();
}

/** As a whole, with its dot. */
function changeExtension(extension: Pieces, rule: Rule & { to: Case }): Pieces {
  const text = textOf(extension);
  const next = inCase(text, rule.to);
  return next === text ? extension : [{ text: next, rule: rule.id }];
}

function remove(stem: Pieces, { at, count }: { at: End; count: number }): Pieces {
  const text = textOf(stem);
  const length = lengthOf(text, at, count);
  return at === "start" ? cut(stem, length, text.length) : cut(stem, 0, text.length - length);
}

/** Letters, Chinese characters and signs that always stand for themselves. */
const SIMPLE = /^[\u0020-\u02ff\u3000-\u3029\u3040-\u3098\u30a0-\u9fff\uff00-\uff9d]*$/;
const segmenter = new Intl.Segmenter();

/** Length of so many characters as people count them; an emoji is one. */
function lengthOf(text: string, at: End, count: number): number {
  if (SIMPLE.test(text)) return Math.min(count, text.length);
  const characters = Array.from(segmenter.segment(text), ({ segment }) => segment);
  const removed = at === "start" ? characters.slice(0, count) : characters.slice(-count);
  return count > 0 ? removed.join("").length : 0;
}

function dateText(ms: number, format: DateFormat): string {
  const date = new Date(ms);
  const two = (value: number) => String(value).padStart(2, "0");
  const year = String(date.getFullYear()).padStart(4, "0");
  const [month, day] = [two(date.getMonth() + 1), two(date.getDate())];
  if (format === "2026-10-18") return `${year}-${month}-${day}`;
  return (format === "261018" ? year.slice(-2) : year) + month + day;
}

/** Why a new name cannot be used, whatever else is in the folder. */
export function problemOf(source: Source, { text, stem }: NewName): NameProblem | null {
  // `.jpg` would be allowed, but nobody wants to lose the whole name.
  if (stem === 0 && extensionStart(source.name, source.isFolder) > 0) return "empty";
  return nameProblem(text);
}
