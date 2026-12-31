import type { FileKind, MatchMethod, SearchHit, TextRange } from "@goodfiles/contracts";
import { expect, test } from "vitest";
import { type Candidate, foundIn, groupResults, stemLength } from "./items";

const command = (title: string): Candidate => ({
  kind: "command",
  key: `command:${title}`,
  id: title,
  icon: undefined,
  title,
  text: title,
  source: "",
  shortcut: undefined,
});

const Glyph = (() => null) as unknown as Extract<Candidate, { kind: "setting" }>["icon"];
const setting = (key: string, text: string, hidden = false): Candidate => ({
  kind: "setting",
  key,
  section: "a.b",
  entry: null,
  icon: Glyph,
  title: "字体",
  page: "外观",
  text,
  hidden,
});

const range = (start: number, end: number): TextRange => ({ start, end });

const hit = (
  name: string,
  method: MatchMethod,
  highlights: TextRange[],
  kind: FileKind = "document",
): SearchHit => ({
  path: `D:\\${name}`,
  name,
  kind,
  size: 1,
  modifiedMs: 1,
  method,
  highlights,
  excerpt: null,
});

const ids = (groups: ReturnType<typeof groupResults>) => groups.map(({ id }) => id);

test("the extension is not part of the length of a name", () => {
  expect(stemLength("计划.docx", "document")).toBe(2);
  expect(stemLength(".gitignore", "text")).toBe(10);
  expect(stemLength("v1.2", "folder")).toBe(4);
});

test("a file that leads stands alone, and others are told apart by how they were found", () => {
  const groups = groupResults(
    [
      hit("项目计划书.docx", "pinyinInitials", [range(0, 4)]),
      hit("新媒介画册.pdf", "pinyinInitials", [range(0, 4)]),
      hit("厦门集美海湾.jpg", "fuzzy", [range(0, 3), range(4, 5)]),
      hit("XMJH-2026.pdf", "prefix", [range(0, 4)]),
    ],
    foundIn([command("显示隐藏侧栏")], [{ candidate: 0, method: "fuzzy", highlights: [] }]),
  );
  expect(ids(groups)).toEqual(["best", "pinyin", "fuzzy", "commands"]);
  expect(groups.map(({ items }) => items.length)).toEqual([1, 1, 2, 1]);
});

test("a command that was typed in full comes before files that only contain the text", () => {
  const found = foundIn(
    [command("刷新")],
    [{ candidate: 0, method: "pinyinInitials", highlights: [range(0, 2)] }],
  );
  const groups = groupResults([hit("清单.xlsx", "substring", [range(5, 7)])], found);
  expect(ids(groups)).toEqual(["commands", "files"]);
  // Also before one that has it at the start.
  expect(ids(groupResults([hit("sx-2026.pdf", "prefix", [range(0, 2)])], found))[0]).toBe(
    "commands",
  );
});

test("a file that was typed in full comes before a part of a command", () => {
  const found = foundIn(
    [command("报价设置")],
    [{ candidate: 0, method: "prefix", highlights: [range(0, 2)] }],
  );
  const groups = groupResults([hit("报价.pdf", "prefix", [range(0, 2)])], found);
  expect(ids(groups)).toEqual(["best", "commands"]);
});

test("the better match of commands and settings comes first", () => {
  const found = foundIn(
    [command("按字体大小排序"), setting("setting:font", "字体")],
    [
      { candidate: 1, method: "exact", highlights: [range(0, 2)] },
      { candidate: 0, method: "substring", highlights: [range(1, 3)] },
    ],
  );
  expect(ids(groupResults([], found))).toEqual(["settings", "commands"]);
});

test("a setting that is found twice is shown once, and by its name", () => {
  const found = foundIn(
    [setting("setting:font", "字体"), setting("setting:font", "字体用于界面。", true)],
    [
      { candidate: 1, method: "prefix", highlights: [range(0, 2)] },
      { candidate: 0, method: "exact", highlights: [range(0, 2)] },
    ],
  );
  expect(found).toHaveLength(1);
  expect(found[0]?.item.highlights).toEqual([range(0, 2)]);
});
