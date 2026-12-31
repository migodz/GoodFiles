import type { AiStatus, McpClient, McpStatus } from "@goodfiles/contracts";
import { expect, test } from "vitest";
import { connectedApps, usesCloud } from "./assistants";

const client: McpClient = {
  id: "a",
  name: "A",
  kind: "other",
  program: null,
  access: "readOnly",
  folders: ["D:\\1"],
  lastUsedMs: null,
};

test("only applications that can see files are counted", () => {
  const status: McpStatus = {
    enabled: true,
    error: null,
    connectCommand: "",
    clients: [
      client,
      { ...client, id: "b", access: "readAndOrganise" },
      { ...client, id: "c", access: "disabled" },
      { ...client, id: "d", folders: [] },
    ],
  };
  expect(connectedApps(status)).toBe(2);
  expect(connectedApps({ ...status, enabled: false })).toBe(0);
});

test("contents only leave the device for a cloud model that is set up and in use", () => {
  const status: AiStatus = {
    enabled: true,
    place: "cloud",
    local: { state: "notInstalled", downloadBytes: 0 },
    cloud: { provider: "a", providerName: "A", baseUrl: "https://example.com", model: "a" },
    providers: [],
  };
  expect(usesCloud(status)).toBe(true);
  expect(usesCloud({ ...status, enabled: false })).toBe(false);
  expect(usesCloud({ ...status, place: "local" })).toBe(false);
  expect(usesCloud({ ...status, cloud: null })).toBe(false);
});
