// Gives the settings their defaults back, but nothing that the person has made or allowed, such
// as tags, excluded folders and how long the history is kept.
import { call } from "../../core/bridge";
import { features } from "../../core/feature";
import { storedAs } from "./entries";
import { codeOf, isMissing } from "./host-errors";
import { readIntegration } from "./integration";

/** Shortening it would delete older records. */
const KEPT = ["settings.historyDays"];
/** Off also while there is no page for them. */
const SWITCHED_OFF = ["ai.enabled", "mcp.enabled"];

/** By name, because no name at all would reset everything. */
export function keysToRestore(): string[] {
  // What a feature without a page stores, such as an open sidebar, is no setting.
  const withPages = features().filter((feature) => feature.settingsSections?.length);
  const keys = new Set([
    ...Object.values(storedAs),
    ...withPages.flatMap((feature) => Object.keys(feature.settings ?? {})),
    ...SWITCHED_OFF,
  ]);
  return [...keys].filter((key) => !KEPT.includes(key));
}

const GLOBAL_SHORTCUT = "Ctrl+Alt+F";

/** False when another application has it. Then the one before stays. */
async function restoreGlobalShortcut(): Promise<boolean> {
  const { shortcut } = await call("shell.globalShortcut");
  if (shortcut === GLOBAL_SHORTCUT) return true;
  try {
    await call("shell.setGlobalShortcut", { shortcut: GLOBAL_SHORTCUT });
    return true;
  } catch (error) {
    if (codeOf(error) === "alreadyExists") return false;
    throw error;
  }
}

async function startWithWindows(): Promise<void> {
  const integration = await call("shell.integration");
  if (integration.startWithWindows) return;
  await call("shell.setIntegration", { ...integration, startWithWindows: true });
  await readIntegration();
}

async function disconnectApps(): Promise<void> {
  const { enabled } = await call("mcp.status");
  if (enabled) await call("mcp.setEnabled", { enabled: false });
}

export interface Restored {
  /** The global shortcut stays another one. */
  shortcutTaken: boolean;
  /** Why some of it was not restored. */
  failure: unknown;
}

/** Fails when the settings themselves cannot be stored. Then nothing has changed. */
export async function restoreDefaults(): Promise<Restored> {
  await call("settings.reset", { keys: keysToRestore() });
  const [shortcut, ...others] = await Promise.allSettled([
    restoreGlobalShortcut(),
    disconnectApps(),
    startWithWindows(),
  ]);
  const failures = [shortcut, ...others]
    .filter((result) => result.status === "rejected")
    .map(({ reason }) => reason)
    // What is not there has nothing to restore.
    .filter((reason) => !isMissing(reason));
  return {
    shortcutTaken: shortcut.status === "fulfilled" && !shortcut.value,
    failure: failures[0] ?? null,
  };
}
