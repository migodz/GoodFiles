import type { ScreenState } from "../../core/feature";

const query = { page: "folder", path: "D:\\工作\\秋季画册项目", settings: "settings.ai" };

/** What a card says in each state of the sample data, see `mock.ts`. */
const shown = {
  ready: "ai.local.installed",
  off: "ai.local.installed",
  missing: "ai.local.notInstalled",
  downloading: "ai.local.downloading",
  paused: "ai.local.paused",
  verifying: "ai.local.verifying",
  outdated: "ai.local.outdated",
  failed: "ai.local.interrupted",
  "no-space": "ai.local.noSpace",
  damaged: "ai.local.damaged",
  cloud: "ai.cloud.configured",
  "cloud-missing": "ai.cloud.notConfigured",
  unavailable: "error.internal",
};

export default Object.entries(shown).map(([state, message]) => ({
  name: `ai-settings-${state}`,
  query: { ...query, state: `ai-${state}` },
  shows: { message },
})) satisfies ScreenState[];
