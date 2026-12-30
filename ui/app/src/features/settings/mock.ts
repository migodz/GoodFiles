import type { TextMatch } from "@goodfiles/contracts";
import { HostError } from "../../core/bridge";
import type { MockHandlers } from "../../core/mock";
import { startParams } from "../../core/params";
import { plainMatches } from "./search";

/** The host knows the readings of all characters. Here a few are enough. */
const readings: Record<string, string> = {
  主: "zhu",
  题: "ti",
  语: "yu",
  言: "yan",
  字: "zi",
  号: "hao",
  外: "wai",
  观: "guan",
};

/** Text by first letters, for example `zt` for 主题. */
function byInitials(text: string, candidates: readonly string[]): TextMatch[] {
  return candidates.flatMap((each, candidate) => {
    const initials = [...each].map((char) => readings[char]?.[0] ?? " ").join("");
    const start = initials.indexOf(text.toLowerCase());
    const highlights = [{ start, end: start + text.length }];
    return start < 0 ? [] : [{ candidate, method: "pinyinInitials" as const, highlights }];
  });
}

/** Settings of features that may not be there yet, to see the page as a whole. */
const everySetting = {
  "folder.density": "comfortable",
  "folder.folderIcons": "contents",
  "frame.textSize": 0,
};

const STORED = "settings";
const stored = (): Record<string, unknown> => JSON.parse(sessionStorage.getItem(STORED) ?? "{}");

export default {
  "settings.get": () => ({
    values: { ...(startParams.state === "every-setting" && everySetting), ...stored() },
  }),
  // Kept until the tab of the browser is closed, so that a reload works like a new start.
  "settings.set": ({ values }) => {
    if (startParams.state === "disk-full") throw new HostError({ code: "diskFull" });
    sessionStorage.setItem(STORED, JSON.stringify({ ...stored(), ...values }));
    return {};
  },
  "search.matchTexts": async ({ text, candidates }) => {
    if (startParams.state === "slow-search") await new Promise((done) => setTimeout(done, 200));
    return {
      matches: [
        ...plainMatches(text, candidates).map((match) => ({ ...match, method: "exact" as const })),
        ...byInitials(text, candidates),
      ],
    };
  },
} satisfies MockHandlers;
