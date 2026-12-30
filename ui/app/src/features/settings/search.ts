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
  /** Which of its texts this is, by how much it says about the setting. */
  rank: Rank;
}

enum Rank {
  Name,
  Choice,
  Group,
  Description,
}

export interface Found {
  section: string;
  entry: string | null;
  label: string;
  /** Matched parts of `label`. */
  highlights: readonly TextRange[];
  /** What matches instead when the name does not. */
  instead: { text: string; highlights: readonly TextRange[] } | null;
}

interface Texts {
  t: (key: string) => string;
  has: (key: string) => boolean;
}

/** Titles of the pages; names, choices, groups and explanations of the settings on them. */
export function candidatesOf(sections: readonly SettingsSection[], { t, has }: Texts): Candidate[] {
  return sections.flatMap(({ id: section, entries = [] }) => {
    const title = t(sectionTitle(section));
    return [
      { section, entry: null, label: title, text: title, rank: Rank.Name },
      ...entries
        .filter(({ shown }) => shown?.() !== false)
        .flatMap(({ id, label: name, group, description, choices = [] }) => {
          const label = t(name);
          const texts = [
            [name, Rank.Name] as const,
            ...choices.map((choice) => [choice, Rank.Choice] as const),
            [group, Rank.Group] as const,
            [description, Rank.Description] as const,
          ];
          return texts.flatMap(([key, rank]) =>
            key !== undefined && (key === name || has(key))
              ? [{ section, entry: id, label, text: t(key), rank }]
              : [],
          );
        }),
    ];
  });
}

/** One result for each setting, in the order of the matches. Those in names go first. */
export function resultsOf(
  candidates: readonly Candidate[],
  matches: readonly Pick<TextMatch, "candidate" | "highlights">[],
): Found[] {
  const best = new Map<string, { candidate: Candidate; highlights: readonly TextRange[] }>();
  for (const { candidate: at, highlights } of matches) {
    const candidate = candidates[at];
    if (!candidate) continue;
    const key = `${candidate.section}\n${candidate.entry ?? ""}`;
    const before = best.get(key);
    // It keeps the place of its first match.
    if (!before || candidate.rank < before.candidate.rank) best.set(key, { candidate, highlights });
  }
  const results = [...best.values()].map(({ candidate, highlights }): Found => {
    const { section, entry, label, text, rank } = candidate;
    return rank === Rank.Name
      ? { section, entry, label, highlights, instead: null }
      : { section, entry, label, highlights: [], instead: { text, highlights } };
  });
  return [
    ...results.filter(({ instead }) => !instead),
    ...results.filter(({ instead }) => instead),
  ];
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
    // Single letters here and there in a sentence are no match.
    const parts = text.trim().split(/\s+/).length;
    const wanted = matches.filter(
      ({ candidate, highlights }) =>
        candidates[candidate]?.rank !== Rank.Description || highlights.length <= parts,
    );
    return resultsOf(candidates, wanted);
  } catch (error) {
    if (!(error instanceof HostError)) throw error;
    return resultsOf(candidates, plainMatches(text, texts));
  }
}
