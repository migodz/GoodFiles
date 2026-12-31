// A small stand-in for the matcher of the host, for the sample data. It knows only the
// characters that are in it, and answers in the order of the sample.
import type { MatchMethod, TextRange } from "@goodfiles/contracts";

const SOUNDS = `an按 ban版 bao报 bi闭笔 biao标 bing并 bu部布补 cai材采 can参 ce侧册测 cha查 chan产 cheng称成
chu出 da大打 dai待 dan单 dang档 dao到 dian点 du读度 ding定 duan端 fang方访 feng风封 gao稿 ge个格 gu谷 guan关管观
gui归 guo国果 hai海 he合和核 hou后 hu互 hua画划花 huan换 huo活或 ji计激级集辑记 jia夹架 jian件建间剪减 jiang江 jiao交
jie介节 jin进金 kai开 kao考 lan栏览 lei类 li历理 liao料 lin林 lu录率 man满 mei媒美 men门 mian面 ming名命 mo模 mu目
nei内 pai排拍 pan盘 pian片 ping屏 qi期企 qian签前 qie切 qing清 qiu秋球 qu取区 quan全 ri日 sao扫 se色 shan山
shang上 she设摄 shen审 shi示式事试 shou收 shu书 shua刷 shui水 su素 suo搜索 ta塔 ti题 ting停 tong同 tu图 tui退
wan湾 wang网 wei尾 wen文 wu物 xi西 xia下厦 xian显限 xiang项享像 xiao小效 xin新 xiu修 xu序续 xuan选 yan研言 yang样
yao要 ye页业 yi一移已 yin隐引音印 ying映影 yong用 yu域与预语 yuan源 zai在 zan暂 zhai摘 zhan展 zhe折 zhi止纸 zhong中重
zhuan转 zhuang装 zi资字 ze择 cang藏 ling令 zhu主 hao号 wai外 dong动 shao少 tai态`;

const soundOf = new Map(
  SOUNDS.split(/\s+/).flatMap((group) => {
    const [, sound = "", characters = ""] = /^([a-z]+)(.+)$/.exec(group) ?? [];
    return [...characters].map((character) => [character, sound] as const);
  }),
);

export interface SampleMatch {
  method: MatchMethod;
  highlights: TextRange[];
}

/** Where the characters are that these letters stand for, one after the other. */
function bySound(name: string, start: number, letters: string): SampleMatch | null {
  let at = start;
  let rest = letters;
  let full = 0;
  while (rest) {
    const sound = soundOf.get(name[at] ?? "");
    if (!sound) return null;
    const length = rest.startsWith(sound) ? sound.length : rest[0] === sound[0] ? 1 : 0;
    if (length === 0) return null;
    if (length > 1) full++;
    rest = rest.slice(length);
    at++;
  }
  const count = at - start;
  const method = full === 0 ? "pinyinInitials" : full === count ? "pinyinFull" : "pinyinMixed";
  return { method, highlights: [{ start, end: at }] };
}

/** The same with something left out between them. */
function withGaps(name: string, letters: string): SampleMatch | null {
  const highlights: TextRange[] = [];
  let next = 0;
  for (let at = 0; at < name.length && next < letters.length; at++) {
    const character = name[at] ?? "";
    // Like the real one, which skips no Latin letters.
    if (soundOf.get(character)?.[0] !== letters[next]) continue;
    next++;
    const last = highlights.at(-1);
    if (last?.end === at) last.end = at + 1;
    else highlights.push({ start: at, end: at + 1 });
  }
  return next === letters.length ? { method: "fuzzy", highlights } : null;
}

export function sampleMatch(text: string, wanted: string): SampleMatch | null {
  const letters = wanted.toLowerCase().replace(/[\s']/g, "");
  const name = text.toLowerCase();
  if (!letters) return null;
  const plain = wanted.trim().toLowerCase();
  const start = name.indexOf(plain);
  if (start >= 0) {
    const method = start > 0 ? "substring" : name.length === plain.length ? "exact" : "prefix";
    return { method, highlights: [{ start, end: start + plain.length }] };
  }
  for (let at = 0; at < name.length; at++) {
    const match = bySound(name, at, letters);
    if (match) return match;
  }
  return letters.length > 2 ? withGaps(name, letters) : null;
}
