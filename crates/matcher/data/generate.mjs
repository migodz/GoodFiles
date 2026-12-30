// Writes pinyin.txt and simplified.txt from published data. Run: node generate.mjs
// Behind a proxy: NODE_USE_ENV_PROXY=1 node generate.mjs

import { writeFileSync } from "node:fs";

const PINYIN = "https://raw.githubusercontent.com/mozillazg/pinyin-data/v0.16.0/";
const OPENCC =
  "https://raw.githubusercontent.com/BYVoid/OpenCC/ver.1.2.0/data/dictionary/TSCharacters.txt";

// Dictionaries of modern Mandarin. The large historical ones are left out on purpose: their
// readings are never typed and would only add wrong matches.
const DICTIONARIES = ["kMandarin_8105", "kTGHZ2013", "kXHC1983", "kHanyuPinlu", "kMandarin"];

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
    }
  }
}

const ascending = (a, b) => (a < b ? -1 : 1);
const pinyin = [...syllables]
  .sort(([a], [b]) => ascending(a, b))
  .map(([syllable, codes]) => {
    const characters = [...codes].sort((a, b) => a - b).map((code) => String.fromCodePoint(code));
    return `${syllable} ${characters.join("")}\n`;
  });
writeFileSync(new URL("pinyin.txt", import.meta.url), pinyin.join(""));

const simplified = [];
for (const line of await lines(OPENCC)) {
  const [from, to] = line.split("\t");
  // A character that comes first in its own list is also used in simplified text.
  const target = to.split(" ")[0];
  if (target === from || !common(from.codePointAt(0)) || !common(target.codePointAt(0))) continue;
  simplified.push(from + target);
}
simplified.sort((a, b) => a.codePointAt(0) - b.codePointAt(0));
writeFileSync(new URL("simplified.txt", import.meta.url), `${simplified.join("\n")}\n`);
