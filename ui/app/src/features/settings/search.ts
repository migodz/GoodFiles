import type { TextMatch, TextRange } from "@goodfiles/contracts";
import { call, HostError } from "../../core/bridge";
import type { SettingsSection } from "../../core/feature";
import { sectionTitle } from "./store";

/** A text that can be found, and where it leads. */
export interface Candidate {
  section: string;
  /** None for the page itself. */
  entry: string | null;
  /** Name of the setting or of the page. */
  label: string;
  text: string;
}

export interface Found {
  section: string;
  entry: string | null;
  label: string;
  /** Matched parts of `label`. Empty when only the explanation or a choice matches. */
  highlights: readonly TextRange[];
}

interface Texts {
  t: (key: string) => string;
  has: (key: string) => boolean;
}

/** Titles of the pages; names, explanations and choices of the settings on them. */
export function candidatesOf(sections: readonly SettingsSection[], { t, has }: Texts): Candidate[] {
  return sections.flatMap(({ id: section, entries = [] }) => {
    const title = t(sectionTitle(section));
    return [
      { section, entry: null, label: title, text: title },
      ...entries
        .filter(({ shown }) => shown?.() !== false)
        .flatMap(({ id, label: name, description, choices = [] }) => {
          const label = t(name);
          const more = [description, ...choices].filter((key) => key !== undefined && has(key));
          return [label, ...more.map((key) => t(String(key)))].map((text) => ({
            section,
            entry: id,
            label,
            text,
          }));
        }),
    ];
  });
}

/** One result for each setting, in the order of the matches. Names go before explanations. */
export function resultsOf(
  candidates: readonly Candidate[],
  matches: readonly Pick<TextMatch, "candidate" | "highlights">[],
): Found[] {
  const found = new Map<string, Found>();
  for (const { candidate, highlights } of matches) {
    const match = candidates[candidate];
    if (!match) continue;
    const { section, entry, label, text } = match;
    const key = `${section}\n${entry ?? ""}`;
    const named = text === label;
    const before = found.get(key);
    if (!before) found.set(key, { section, entry, label, highlights: named ? highlights : [] });
    else if (named && before.highlights.length === 0) before.highlights = highlights;
  }
  const results = [...found.values()];
  const named = ({ highlights }: Found) => highlights.length > 0;
  return [...results.filter(named), ...results.filter((result) => !named(result))];
}

/** Without Pinyin, for a host that cannot match texts. */
export function plainMatches(text: string, candidates: readonly string[]) {
  const wanted = text.toLowerCase();
  return candidates.flatMap((each, candidate) => {
    const start = each.toLowerCase().indexOf(wanted);
    return start < 0 ? [] : [{ candidate, highlights: [{ start, end: start + wanted.length }] }];
  });
}

export async function searchSettings(
  text: string,
  candidates: readonly Candidate[],
): Promise<Found[]> {
  const texts = candidates.map((candidate) => candidate.text);
  try {
    const { matches } = await call("search.matchTexts", { text, candidates: texts });
    return resultsOf(candidates, matches);
  } catch (error) {
    if (!(error instanceof HostError)) throw error;
    return resultsOf(candidates, plainMatches(text, texts));
  }
}
