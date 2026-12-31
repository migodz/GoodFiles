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

/** The dialogs, each with a message that only it shows. */
const dialogs = {
  "ask-images": { state: "ai-cloud_images", message: "ai.consent.cloud" },
  "ask-contents": { state: "ai-ready_contents", message: "ai.consent.contents" },
  "ask-mixed": { state: "ai-ready_mixed", message: "ai.consent.scope" },
  "ask-folder": { state: "ai-ready_folder", message: "ai.consent.scope" },
  "ask-search": { state: "ai-ready_search", message: "ai.consent.searchScope" },
  setup: { state: "ai-cloud_setup", message: "ai.cloud.testHint" },
  "setup-new": { state: "ai-cloud-missing_setup", message: "ai.cloud.testHint" },
};

export default [
  ...Object.entries(shown).map(([state, message]) => ({
    name: `ai-settings-${state}`,
    query: { ...query, state: `ai-${state}` },
    shows: { message },
  })),
  ...Object.entries(dialogs).map(([name, { state, message }]) => ({
    name: `ai-${name}`,
    query: { page: query.page, path: query.path, state },
    shows: { role: "dialog", message },
  })),
] satisfies ScreenState[];
