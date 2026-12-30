// Writes pinyin.txt, tones.txt, simplified.txt and accents.txt from published data.
// Run: node generate.mjs
// Behind a proxy: NODE_USE_ENV_PROXY=1 node generate.mjs

import { writeFileSync } from "node:fs";

const PINYIN = "https://raw.githubusercontent.com/mozillazg/pinyin-data/v0.16.0/";
const OPENCC =
  "https://raw.githubusercontent.com/BYVoid/OpenCC/ver.1.2.0/data/dictionary/TSCharacters.txt";

// Dictionaries of modern Mandarin. The large historical ones are left out on purpose: their
// readings are never typed and would only add wrong matches.
const DICTIONARIES = ["kMandarin_8105", "kMandarin", "kTGHZ2013", "kXHC1983", "kHanyuPinlu"];

const TONE_MARKS = /[\u0300\u0301\u0304\u030c]/g;

// Usual tones that no rule finds, because only dictionaries sorted by tone have them, as in
// `膀胱` and `家雀`, or because the simplified form does not have them.
const PREFERRED = new Map("膀páng 雀qiǎo 那nèi 閤gé".split(" ").map((s) => [s[0], s.slice(1)]));

// Read with the tone of the simplified form, although the dictionaries list these forms only with
// another one: that of Taiwan, an older one, such as `績` (`jī`), or none, as for `價` and `吶`.
const MAINLAND =
  "㓨倲傌價吶嚕擼曏梲氌熅獁磑籛紬絅綏縹績蜆謾譙跡蹟釙釤釩鈮鈹鉕鉺銻鏑鏹鐐鐧鐯鑭闕餾馴鮍鯡鳬鶻";

async function lines(url) {
  const answer = await fetch(url);
  if (!answer.ok) throw new Error(`${url}: ${answer.status}`);
  const text = await answer.text();
  return text
    .split("\n")
    .map((line) => line.replace(/#.*/, "").trimEnd())
    .filter(Boolean);
}

/** Without tone; `v` stands for `ü`, as on a keyboard. */
const letters = (reading) =>
  reading
    .normalize("NFD")
    .replaceAll("u\u0308", "v")
    .replace(/\p{M}/gu, "");

/**
 * With the tone mark on `a` or `e`, else on the `o` of `ou`, else on the last vowel. The data has
 * it wrong for `恷`.
 */
function marked(reading) {
  const parts = reading.normalize("NFD");
  const marks = parts.match(TONE_MARKS) ?? [];
  // `瓲` is read as two syllables.
  if (marks.length !== 1 || !/[aeiou]/.test(parts)) return reading.normalize("NFC");
  return parts
    .replace(TONE_MARKS, "")
    .replace(/[ae]\u0302?|o(?=u)|[iou]\u0308?(?![\u0308aeiou])/, `$&${marks[0]}`)
    .normalize("NFC");
}
const isNeutral = (reading) => !reading.normalize("NFD").match(TONE_MARKS);

const common = (code) => (code >= 0x3400 && code <= 0x9fff) || code === 0x3007;

// `〇`, as in `二〇二六年`, is missing in this version of the data.
const syllables = new Map([["ling", new Set([0x3007])]]);
const kept = new Set();
/** The usual syllable of each character: the first one in the first dictionary that has it. */
const usual = new Map([[0x3007, "ling"]]);
/** What each dictionary says, with tones. */
const sources = new Map(DICTIONARIES.map((name) => [name, new Map()]));
for (const [rank, name] of DICTIONARIES.entries()) {
  for (const line of await lines(`${PINYIN}${name}.txt`)) {
    const [code, readings] = line.split(":");
    const number = Number.parseInt(code.slice(2), 16);
    // Beyond the common blocks only what the Chinese standard list of 2013 contains.
    if (rank === 0) kept.add(number);
    if (!common(number) && !kept.has(number)) continue;
    const all = readings.trim().split(/[, ]+/).map(marked);
    sources.get(name).set(number, all);
    for (const reading of all) {
      const syllable = letters(reading);
      if (!/^[a-z]{1,6}$/.test(syllable)) throw new Error(`${line}: ${syllable}`);
      if (!syllables.has(syllable)) syllables.set(syllable, new Set());
      syllables.get(syllable).add(number);
      if (!usual.has(number)) usual.set(number, syllable);
    }
  }
}
sources.get("kMandarin").set(0x3007, ["líng"]);

/** The forms with tone of one syllable that a dictionary has for a character. */
const listed = (name, code, syllable) =>
  (sources.get(name).get(code) ?? []).filter((reading) => letters(reading) === syllable);
const listedAnywhere = (code, syllable) =>
  DICTIONARIES.flatMap((name) => listed(name, code, syllable));

/** The usual tone of a character for one of the syllables that the dictionaries list. */
function ownTone(code, syllable) {
  const preferred = PREFERRED.get(String.fromCodePoint(code));
  if (preferred && letters(preferred) === syllable) return preferred;
  const [first] = listed("kMandarin_8105", code, syllable);
  const unihan = listed("kMandarin", code, syllable);
  const standard = listed("kTGHZ2013", code, syllable);
  if (first && (first === unihan[0] || standard.includes(first))) return first;
  // Where neither of the other two newer dictionaries agrees, they know better: `框` is `kuàng`.
  // For the other syllables of a character, the dictionary that sorts by frequency goes before
  // those that sort by tone.
  const readings = first
    ? [...standard, ...unihan, first]
    : [
        ...unihan,
        ...listed("kHanyuPinlu", code, syllable),
        ...standard,
        ...listed("kXHC1983", code, syllable),
      ];
  return readings.find((reading) => !isNeutral(reading)) ?? readings[0];
}
/** With tone, by syllable and character. */
const toned = new Map(
  [...syllables].map(([syllable, codes]) => [
    syllable,
    new Map([...codes].map((code) => [code, ownTone(code, syllable)])),
  ]),
);

// A reading from the time when these were rare characters of their own. Nobody types it, and
// `gongan` would find `工厂`.
for (const c of "广厂") syllables.get("an").delete(c.codePointAt(0));

// Two forms of one character in everyday use, which the list below keeps apart.
const EVERYDAY = [
  ["著", "着"],
  ["帐", "账"],
  ["甚", "什"],
];
const simplified = new Map(EVERYDAY);
for (const line of await lines(OPENCC)) {
  const [from, to] = line.split("\t");
  if (!common(from.codePointAt(0))) continue;
  // Some come first in their own list, because simplified text uses them as well.
  const target = to.split(" ").find((c) => c !== from && common(c.codePointAt(0)));
  if (target) simplified.set(from, simplified.get(target) ?? target);
}
const pairs = [...simplified].sort(([a], [b]) => a.codePointAt(0) - b.codePointAt(0));
writeFileSync(
  new URL("simplified.txt", import.meta.url),
  pairs.map((pair) => `${pair.join("")}\n`).join(""),
);
// Both forms count as one character, so what is said of one holds for the other: `鉆石` is read
// like `钻石`.
for (const codes of syllables.values()) {
  for (const [from, to] of pairs) {
    if (codes.has(to.codePointAt(0))) codes.add(from.codePointAt(0));
  }
}

// `縝` is mostly read `zhen`, like `缜`. Characters of the standard list are used in simplified
// text as well and keep their own reading, such as `乾` in `乾隆`.
for (const [from, to] of pairs) {
  const reading = usual.get(to.codePointAt(0));
  if (reading && !kept.has(from.codePointAt(0))) usual.set(from.codePointAt(0), reading);
}
// The same for the tones, except where the simplified form stands for several characters: `髮` is
// `fà`, not `fā`. The dictionary of 1983 lists these on their own. A tone that the one of 2013
// does not have for the simplified form is out of date, such as `jī` for `跡`.
const borrowed = new Set();
for (const [syllable, tones] of toned) {
  for (const [from, to] of pairs) {
    const [code, simple] = [from.codePointAt(0), to.codePointAt(0)];
    const reading = tones.get(simple);
    if (!reading || (tones.has(code) && (kept.has(code) || PREFERRED.has(from)))) continue;
    const own = listed("kXHC1983", code, syllable).filter((own) => !isNeutral(own));
    const standard = listed("kTGHZ2013", simple, syllable);
    const other = own.includes(reading) ? undefined : own.find((own) => standard.includes(own));
    tones.set(code, other ?? reading);
    if (listedAnywhere(code, syllable).length === 0) borrowed.add(syllable + from);
  }
}
// Every tone is one that a dictionary has for the character itself, unless its syllable comes from
// the simplified form as well.
const foreign = [];
for (const [syllable, tones] of toned) {
  for (const [code, reading] of tones) {
    const c = String.fromCodePoint(code);
    if (borrowed.has(syllable + c) || listedAnywhere(code, syllable).includes(reading)) continue;
    foreign.push(c);
  }
}
if (foreign.sort().join("") !== [...MAINLAND].sort().join("")) {
  throw new Error(`Tones from elsewhere: ${foreign.join("")}`);
}

const ascending = (a, b) => (a < b ? -1 : 1);
const pinyin = [];
const tones = [];
for (const [syllable, codes] of [...syllables].sort(([a], [b]) => ascending(a, b))) {
  const sorted = [...codes].sort((a, b) => a - b);
  const [first, others] = [true, false].map((first) =>
    sorted.filter((code) => (usual.get(code) === syllable) === first),
  );
  pinyin.push(
    `${syllable} ${String.fromCodePoint(...first)} ${String.fromCodePoint(...others)}\n`,
  );
  // The forms with tone, then for each character of the line above the number of its form.
  const readings = [...first, ...others].map((code) => toned.get(syllable).get(code));
  const forms = [...new Set(readings)].sort(ascending);
  if (forms.length > 10 || forms.includes(undefined)) throw new Error(`${syllable}: ${forms}`);
  tones.push(`${forms.join(" ")} ${readings.map((reading) => forms.indexOf(reading)).join("")}\n`);
}
writeFileSync(new URL("pinyin.txt", import.meta.url), pinyin.join(""));
writeFileSync(new URL("tones.txt", import.meta.url), tones.join(""));

// Lower case letters with an accent, and characters of half or full width. The Unicode data is
// part of the JavaScript engine.
const RANGES = [
  [0xa1, 0x52f],
  [0x1e00, 0x1fff],
  [0x3041, 0x30ff],
  [0xff61, 0xff9f],
  [0xffe0, 0xffe6],
];
const accents = new Map([..."dđ dð oø lł hħ tŧ iı σς".split(" ")].map(([base, c]) => [c, base]));
for (const [first, last] of RANGES) {
  for (let code = first; code <= last; code++) {
    const c = String.fromCodePoint(code);
    const base = c.normalize("NFKD").replace(/\p{M}/gu, "");
    if (base !== c && c.toLowerCase() === c && /^[\p{L}\p{N}\p{S}]$/u.test(base)) {
      accents.set(c, accents.get(base) ?? base);
    }
  }
}
const bases = new Map();
for (const [c, base] of accents) bases.set(base, (bases.get(base) ?? "") + c);
writeFileSync(
  new URL("accents.txt", import.meta.url),
  [...bases]
    .sort(([a], [b]) => ascending(a, b))
    .map(([base, all]) => `${base} ${all}\n`)
    .join(""),
);
