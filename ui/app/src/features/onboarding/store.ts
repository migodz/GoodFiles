// What is chosen at the first use. Theme and language change at once, like in the settings.
// Everything else takes effect when the main window appears.
import type { AiStatus, ErrorCode, Location } from "@goodfiles/contracts";
import { create } from "zustand";
import { call, HostError, on } from "../../core/bridge";
import { loadLocations, locationAt, useLocations } from "../../core/locations";
import { notify } from "../../core/notice";
import { startParams } from "../../core/params";
import { setSetting, useSettings } from "../../core/settings";
import { openSettings, sections } from "../settings/store";
import { DONE, leaveFirstUse, useFirstUse } from "./first-use";

export const LAST_STEP = 3;

export type AiChoice = "local" | "cloud" | "none";

interface State {
  step: number;
  /** Locations whose switch was pressed, by path. */
  switched: Readonly<Record<string, boolean>>;
  /** How long indexing takes, by path. `null` when that cannot be told. */
  minutes: Readonly<Record<string, number | null>>;
  /** Folders pinned in File Explorer, once they are read. */
  quickAccess: readonly string[] | null;
  quickAccessError: ErrorCode | null;
  importFolders: boolean;
  defaultManager: boolean;
  ai: AiChoice;
  aiStatus: AiStatus | null;
  aiError: ErrorCode | null;
}

export const useOnboarding = create<State>(() => ({
  step: Math.min(Math.max(startParams.onboarding, 1), LAST_STEP),
  switched: {},
  minutes: {},
  quickAccess: null,
  quickAccessError: null,
  importFolders: true,
  defaultManager: false,
  ai: "none",
  aiStatus: null,
  aiError: null,
}));
const { getState, setState } = useOnboarding;

const codeOf = (error: unknown): ErrorCode =>
  error instanceof HostError ? error.info.code : "internal";

export async function readQuickAccess(): Promise<void> {
  try {
    const { paths } = await call("shell.quickAccess");
    setState({ quickAccess: paths, quickAccessError: null });
  } catch (error) {
    setState({ quickAccessError: codeOf(error) });
  }
}

async function readAi(): Promise<void> {
  try {
    setState({ aiStatus: await call("ai.status"), aiError: null });
  } catch (error) {
    setState({ aiError: codeOf(error) });
  }
}

/** Drives that stay, and what is connected. A card reader or a DVD is not worth an index. */
export const indexable = (items: readonly Location[]): readonly Location[] =>
  items.filter(({ kind, online }) => kind === "fixed" || (kind === "network" && online));

export const isIndexed = ({ path, kind }: Location, switched: State["switched"]): boolean =>
  switched[path] ?? kind === "fixed";

let estimated = "";
async function estimate(): Promise<void> {
  const paths = indexable(useLocations.getState().items).map(({ path }) => path);
  const asked = paths.join("|");
  if (asked === "" || asked === estimated) return;
  estimated = asked;
  // Only a hint, which is left out without an answer.
  const answer = await call("search.estimateIndexing", { paths }).catch(() => null);
  // A newer question has taken its place.
  if (asked !== estimated) return;
  setState({
    minutes: Object.fromEntries(paths.map((path, i) => [path, answer?.minutes[i] ?? null])),
  });
}

/** Reads what the later steps show. Returns what stops following it. */
export function prepare(): () => void {
  void readQuickAccess();
  void readAi();
  void estimate();
  const stops = [
    useLocations.subscribe(() => void estimate()),
    on("ai.statusChanged", (aiStatus) => setState({ aiStatus, aiError: null })),
  ];
  return () => {
    for (const stop of stops) stop();
  };
}

export function goTo(step: number): void {
  if (step === LAST_STEP && getState().aiError) void readAi();
  setState({ step });
}

export function switchLocation(path: string, indexed: boolean): void {
  setState(({ switched }) => ({ switched: { ...switched, [path]: indexed } }));
}

let marked = false;
/** Changes a setting at once. */
export function choose(key: string, value: string): void {
  if (!marked && useSettings.getState()[DONE] === undefined) {
    // Something is stored from now on. If the application ends before the last step, the next
    // start would otherwise not look like the first one.
    call("settings.set", { values: { [DONE]: false } }).catch(() => undefined);
  }
  marked = true;
  void setSetting(key, value);
}

/** The main window is there already. What fails says why, and can be tried again. */
async function attempt(text: string, work: () => Promise<unknown>): Promise<void> {
  try {
    await work();
  } catch (error) {
    notify({
      id: text,
      kind: "error",
      text,
      detail: `error.${codeOf(error)}`,
      action: { text: "common.retry", run: () => attempt(text, work) },
    });
  }
}

const locationsLoaded = () =>
  new Promise<void>((resolve) => {
    if (useLocations.getState().loaded) return resolve();
    const stop = useLocations.subscribe(({ loaded }) => {
      if (!loaded) return;
      stop();
      resolve();
    });
  });

async function saveLocations(): Promise<void> {
  await locationsLoaded();
  if (useLocations.getState().error) await loadLocations();
  const { items, error } = useLocations.getState();
  if (error) throw new HostError(error);
  const listed = indexable(items);
  if (listed.length === 0) return;
  const { switched } = getState();
  // The new list replaces the old one, which can come from an earlier installation.
  const { locations, excluded } = await call("search.indexStatus");
  await call("search.setLocations", {
    locations: [
      ...listed.map((each) => ({ path: each.path, enabled: isIndexed(each, switched) })),
      ...locations
        .filter(({ path }) => !locationAt(path, listed))
        .map(({ path, enabled }) => ({ path, enabled })),
    ],
    excluded,
  });
}

async function importFolders(): Promise<void> {
  const paths = getState().quickAccess ?? (await call("shell.quickAccess")).paths;
  if (paths.length === 0) return;
  const favorites = (await call("library.favorites")).items.map(({ path }) => path);
  const present = new Set(favorites.map((path) => path.toLowerCase()));
  const added = paths.filter((path) => !present.has(path.toLowerCase()));
  if (added.length > 0) await call("library.setFavorites", { paths: [...favorites, ...added] });
}

async function installLocalModel(): Promise<void> {
  const state = getState().aiStatus?.local.state;
  if (state !== "installed" && state !== "downloading") await call("ai.installLocal");
}

async function setUpCloudModel(): Promise<void> {
  const page = sections().find(({ id }) => id.startsWith("ai."));
  if (!page) throw new HostError({ code: "unavailable" });
  await openSettings(page.id, "settings.ai.cloud");
}

/**
 * Shows the main window. What was chosen takes effect, and defaults do for steps that were not
 * reached. Windows itself changes only when all steps were `completed`.
 */
export function finish(completed: boolean): void {
  // It can still be pressed while it fades out.
  if (!useFirstUse.getState().open) return;
  leaveFirstUse();
  const { importFolders: imports, defaultManager, ai } = getState();
  void attempt("onboarding.notSaved", () => call("settings.set", { values: { [DONE]: true } }));
  void attempt("onboarding.indexFailed", saveLocations);
  if (imports) void attempt("onboarding.importFailed", importFolders);
  if (completed && defaultManager) {
    // Always both values. Running in the background is on by default, see the settings.
    const wanted = { defaultFileManager: true, startWithWindows: true };
    void attempt("onboarding.defaultManagerFailed", () => call("shell.setIntegration", wanted));
  }
  if (ai === "local") void attempt("onboarding.localModelFailed", installLocalModel);
  if (ai === "cloud") void attempt("onboarding.aiCloudTitle", setUpCloudModel);
}
