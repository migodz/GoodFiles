import type { ScreenState } from "../../core/feature";

const query = { page: "folder", path: "D:\\工作\\秋季画册项目", settings: "settings.mcp" };

/** What the page says in each state of the sample data, see `mock.ts`. */
const shown = {
  connected: "mcp.appStatus",
  off: "mcp.appStatus",
  empty: "mcp.appsEmpty",
  many: "mcp.neverUsed",
  failed: "mcp.failed",
  unavailable: "error.internal",
};

export default Object.entries(shown).map(([state, message]) => ({
  name: `mcp-settings-${state}`,
  query: { ...query, state: `mcp-${state}` },
  shows: { message },
})) satisfies ScreenState[];
