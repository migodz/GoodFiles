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

const common = (code) => (code >= 0x3400 && code <= 0x9fff) || code === 0x3007;

// `〇`, as in `二〇二六年`, is missing in this version of the data.
const syllables = new Map([["ling", new Set([0x3007])]]);
const kept = new Set();
/** The usual syllable of each character: the first one in the first dictionary that has it. */
const usual = new Map([[0x3007, "ling"]]);
/** With tone, by syllable and character: again the first one in the first dictionary. */
const toned = new Map([["ling", new Map([[0x3007, "líng"]])]]);
for (const [rank, name] of DICTIONARIES.entries()) {
  for (const line of await lines(`${PINYIN}${name}.txt`)) {
    const [code, readings] = line.split(":");
    const number = Number.parseInt(code.slice(2), 16);
    // Beyond the common blocks only what the Chinese standard list of 2013 contains.
    if (rank === 0) kept.add(number);
    if (!common(number) && !kept.has(number)) continue;
    for (const reading of readings.trim().split(/[, ]+/)) {
      const syllable = letters(reading);
      if (!/^[a-z]{1,6}$/.test(syllable)) throw new Error(`${line}: ${syllable}`);
      if (!syllables.has(syllable)) syllables.set(syllable, new Set());
      syllables.get(syllable).add(number);
      if (!usual.has(number)) usual.set(number, syllable);
      if (!toned.has(syllable)) toned.set(syllable, new Map());
      const tones = toned.get(syllable);
      if (!tones.has(number)) tones.set(number, reading.normalize("NFC"));
    }
  }
}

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
// The same for the tones.
for (const tones of toned.values()) {
  for (const [from, to] of pairs) {
    const [code, reading] = [from.codePointAt(0), tones.get(to.codePointAt(0))];
    if (reading && !(kept.has(code) && tones.has(code))) tones.set(code, reading);
  }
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
