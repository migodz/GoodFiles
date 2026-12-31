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

const settings = Object.entries(shown).map(([state, message]) => ({
  name: `mcp-settings-${state}`,
  query: { ...query, state: `mcp-${state}` },
  shows: { message },
}));

const folder = { page: "folder", path: "D:\\下载" };
/** Requests of other applications, see `mock-requests.ts`, with what their dialogs say. */
const dialogs = {
  connect: "mcp.requestConnectDescription",
  stranger: "mcp.accessOrganize",
  move: "mcp.requestDescription",
  rename: "mcp.requestDescription",
  create: "mcp.requestDescription",
  nested: "mcp.requestDescription",
  problems: "error.inUse",
  long: "mcp.requestDescription",
  many: "mcp.requestDescription",
  unknown: "mcp.unknownProgram",
};
const requests = Object.entries(dialogs).map(([state, message]) => ({
  name: `mcp-request-${state}`,
  query: { ...folder, state: `mcp-request-${state}-open` },
  shows: { message },
}));

export default [
  ...settings,
  ...requests,
  {
    name: "mcp-request-notice",
    query: { ...folder, state: "mcp-request-move" },
    shows: { message: "mcp.requestMoveTitle" },
  },
  {
    name: "mcp-request-notice-long",
    query: { ...folder, state: "mcp-request-stranger" },
    shows: { message: "mcp.requestConnectTitle" },
  },
  {
    name: "mcp-request-above-settings",
    query: { ...query, state: "mcp-request-move-open" },
    shows: { message: "mcp.requestDescription" },
  },
] satisfies ScreenState[];
