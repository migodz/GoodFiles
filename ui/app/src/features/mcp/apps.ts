import type { McpClient } from "@goodfiles/contracts";
import type { Translator } from "@goodfiles/i18n";
import { agoText } from "../settings/dates";

const comparable = ({ name }: McpClient): string => name.trim().toLowerCase();

/** Applications name themselves, so two of them can have the same name. */
export function sameNames(clients: readonly McpClient[]): ReadonlySet<string> {
  const count = new Map<string, number>();
  for (const client of clients) {
    count.set(comparable(client), (count.get(comparable(client)) ?? 0) + 1);
  }
  return new Set(
    clients.filter((client) => (count.get(comparable(client)) ?? 0) > 1).map(({ id }) => id),
  );
}

/** When an application was here last, and what it can see. `path` stands for its only folder. */
export function appText({ folders, lastUsedMs }: McpClient, text: Translator, path = folders[0]) {
  const { t } = text;
  if (path === undefined) return t("mcp.noFolders");
  if (lastUsedMs === null) return t("mcp.neverUsed");
  const time = agoText(new Date(lastUsedMs), text);
  return folders.length === 1
    ? t("mcp.appStatus", { time, path })
    : t("mcp.appStatusFolders", { time, count: folders.length });
}

/** What its status does not say, one for each line. */
export function moreAbout(client: McpClient, sameName: boolean): string[] {
  const { folders, lastUsedMs, program } = client;
  return [
    ...(folders.length > 1 || lastUsedMs === null ? folders : []),
    ...(sameName && program !== null ? [program] : []),
  ];
}
