import type { McpClient, McpStatus } from "@goodfiles/contracts";
import { HostError } from "../../core/bridge";
import type { MockHandlers, MockHost } from "../../core/mock";
import { now, startParams } from "../../core/params";
import { sampleSettings } from "../settings/mock";
import { requestHandlers } from "./mock-requests";

const MINUTE = 60_000;
const { state } = startParams;

const yesterdayAt = (hours: number, minutes: number): number => {
  const date = now();
  date.setDate(date.getDate() - 1);
  return date.setHours(hours, minutes, 0, 0);
};

const desk: McpClient = {
  id: "desk",
  name: "Claude Desktop",
  kind: "other",
  program: "C:\\Program Files\\Claude\\claude.exe",
  access: "readAndOrganise",
  folders: ["D:\\工作"],
  lastUsedMs: now().getTime() - 5 * MINUTE,
};
const editor: McpClient = {
  id: "editor",
  name: "Visual Studio Code",
  kind: "codeEditor",
  program: "C:\\Program Files\\Microsoft VS Code\\Code.exe",
  access: "readOnly",
  folders: ["D:\\工作\\网站"],
  lastUsedMs: yesterdayAt(16, 20),
};
const both = [desk, editor];
/** What can be special about them, one of each. */
const many: McpClient[] = [
  { ...desk, folders: ["D:\\工作", "D:\\下载", "\\\\nas\\studio"] },
  editor,
  {
    ...editor,
    id: "editor-2",
    program: "D:\\工具\\VSCode-win32-x64\\Code.exe",
    access: "disabled",
    folders: ["D:\\工作\\归档\\2024\\秋季画册项目合同与报价以及全部往来文件\\印刷素材与校样\\封面"],
    lastUsedMs: now().getTime() - 9 * 24 * 60 * MINUTE,
  },
  {
    ...desk,
    id: "none",
    name: "Catalogue and Correspondence Assistant for Small Publishing Houses and Studios",
    access: "disabled",
    folders: [],
    lastUsedMs: now().getTime() - 40 * 24 * 60 * MINUTE,
  },
  { ...desk, id: "new", name: "Desk Assistant", access: "readOnly", lastUsedMs: null },
];

const samples: Record<string, { clients: readonly McpClient[]; enabled?: boolean }> = {
  "mcp-connected": { clients: both, enabled: true },
  "mcp-off": { clients: both },
  "mcp-empty": { clients: [], enabled: true },
  "mcp-many": { clients: many, enabled: true },
  "mcp-failed": { clients: both, enabled: true },
  "mcp-refuses": { clients: both, enabled: true },
  "mcp-unavailable": { clients: [], enabled: true },
  "apps-connected": { clients: both, enabled: true },
  "apps-cloud": { clients: both, enabled: true },
};
const sample = samples[state ?? ""];
if (sample?.enabled) sampleSettings.add({ "mcp.enabled": true });

let clients = sample?.clients ?? [];
let error: McpStatus["error"] = state === "mcp-failed" ? { code: "inUse" } : null;

const status = (): McpStatus => {
  const enabled = sampleSettings.read("mcp.enabled") === true;
  return {
    enabled,
    error: enabled ? error : null,
    connectCommand: "goodfiles mcp --stdio",
    clients: [...clients],
  };
};
const change = (host: MockHost): McpStatus => {
  host.emit("mcp.statusChanged", status());
  return status();
};
const soon = () => new Promise((done) => setTimeout(done, 40));
const refuses = () => {
  if (state === "mcp-refuses") throw new HostError({ code: "internal" });
};

sampleSettings.follow((_, host) => void change(host));

export default {
  ...requestHandlers,
  "mcp.status": () => {
    if (state === "mcp-unavailable") throw new HostError({ code: "internal" });
    return status();
  },
  "mcp.restart": async (_, host) => {
    await soon();
    error = null;
    return change(host);
  },
  "mcp.updateClient": async ({ id, access, folders }, host) => {
    await soon();
    refuses();
    clients = clients.map((each) => (each.id === id ? { ...each, access, folders } : each));
    return change(host);
  },
  "mcp.removeClient": async ({ id }, host) => {
    await soon();
    refuses();
    clients = clients.filter((each) => each.id !== id);
    return change(host);
  },
  "shell.setClipboardText": ({ text }) => {
    sessionStorage.setItem("copied", text);
    return {};
  },
} satisfies MockHandlers;
