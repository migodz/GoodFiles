import type { AiStatus, CloudModel, LocalModel } from "@goodfiles/contracts";
import { Translator } from "@goodfiles/i18n";
import { beforeEach, expect, test, vi } from "vitest";
import { connect, type Transport } from "../../core/bridge";
import { installFeatures } from "../../core/feature";
import { useNotices } from "../../core/notice";
import { loadSettings, useSettings } from "../../core/settings";
import { useDialogs } from "./dialogs";
import feature from "./index";
import en from "./messages/en.json";
import zh from "./messages/zh-CN.json";
import { chooseModel, failureOf, localText } from "./model";
import { serviceName } from "./service";
import { useAi } from "./status";

const chinese = new Translator("zh-CN", zh);
const english = new Translator("en", en);
const GB = 1024 ** 3;

const cloud: CloudModel = {
  provider: "sample",
  providerName: "Sample Cloud",
  baseUrl: "https://api.example.com/v1",
  model: "sample-large",
};
const providers: AiStatus["providers"] = [
  { id: "sample", name: "Sample Cloud", baseUrl: "https://api.example.com/v1", models: [] },
  { id: "other", name: "", baseUrl: "", models: [] },
];
const status = (change: Partial<AiStatus>): AiStatus => ({
  enabled: true,
  place: "local",
  local: { state: "installed", bytes: 4.2 * GB },
  cloud: null,
  providers,
  ...change,
});

test("amounts are said in the unit that both have, once in English", () => {
  const local = (doneBytes: number): LocalModel => ({
    state: "downloading",
    doneBytes,
    totalBytes: 4.2 * GB,
  });
  expect(localText(local(1.3 * GB), chinese)).toBe("正在下载，1.3 GB，共 4.2 GB");
  expect(localText(local(1.3 * GB), english)).toBe("Downloading, 1.3 of 4.2 GB");
  expect(localText(local(0.5 * GB), english)).toBe("Downloading, 512 MB of 4.2 GB");
});

test("each state of the local model has its text", () => {
  const amounts = { doneBytes: 1.3 * GB, totalBytes: 4.2 * GB };
  const say = (local: LocalModel) => localText(local, chinese);
  expect(say({ state: "notInstalled", downloadBytes: 4.2 * GB })).toBe("未安装，需下载 4.2 GB");
  expect(say({ state: "installed", bytes: 4.2 * GB })).toBe("已安装，占用 4.2 GB");
  expect(say({ state: "verifying" })).toBe("正在校验下载的文件");
  expect(say({ state: "paused", ...amounts })).toBe("下载已暂停，1.3 GB，共 4.2 GB");
  expect(say({ state: "failed", error: { code: "network" }, ...amounts })).toBe(
    "下载未完成，1.3 GB，共 4.2 GB",
  );
  // What is downloaded, not what the old one takes.
  expect(say({ state: "outdated", bytes: 4.2 * GB, downloadBytes: 2 * GB })).toContain("2 GB");
});

test("a download that ended early says what can be done", () => {
  const failed = (code: "network" | "diskFull" | "corrupt" | "internal"): LocalModel => ({
    state: "failed",
    error: { code },
    doneBytes: 0,
    totalBytes: 1,
  });
  expect(failureOf(failed("diskFull"))).toBe("ai.local.noSpace");
  expect(failureOf(failed("corrupt"))).toBe("ai.local.damaged");
  expect(failureOf(failed("network"))).toBe("ai.local.interrupted");
  expect(failureOf(failed("internal"))).toBe("ai.local.interrupted");
  expect(failureOf({ state: "verifying" })).toBeNull();
  expect(failureOf(undefined)).toBeNull();
});

test("a changed address is named instead of the service it does not belong to", () => {
  const at = (baseUrl: string) => serviceName({ ...cloud, baseUrl }, providers);
  expect(at("https://api.example.com/v1")).toBe("Sample Cloud");
  expect(at("https://api.example.com/v2")).toBe("Sample Cloud");
  expect(at("https://relay.example.net:8443/v1")).toBe("relay.example.net:8443");
  expect(serviceName({ ...cloud, provider: "other", providerName: "Own" }, providers)).toBe("Own");
});

let requests: { id: number; method: string; params?: unknown }[];
let receive: Parameters<Transport["start"]>[0];
const settled = () => new Promise((resolve) => setTimeout(resolve));
const notices = () => useNotices.getState().notices.map(({ text }) => text);

async function start(values: Record<string, unknown>, now: AiStatus) {
  requests = [];
  installFeatures([feature]);
  connect({
    start: (to) => {
      receive = to;
    },
    send: (request) => requests.push(request),
  });
  const loaded = loadSettings();
  receive.message({ id: requests.shift()?.id, result: { values } });
  await loaded;
  useAi.setState({ status: now });
}

beforeEach(() => useNotices.setState({ notices: [] }));

test("what the local model may read is asked again together with the change", async () => {
  await start(
    { "ai.model": "local", "ai.readContents": "allow", "ai.readImages": "deny" },
    status({ cloud }),
  );
  const chosen = chooseModel("cloud");
  await settled();
  // One request: at no time is the cloud model chosen while contents are still allowed.
  expect(requests).toEqual([
    expect.objectContaining({
      method: "settings.set",
      params: { values: { "ai.model": "cloud", "ai.readContents": "ask" } },
    }),
  ]);
  expect(notices()).toEqual([]);
  receive.message({ id: requests[0]?.id, result: {} });
  await chosen;
  expect(notices()).toEqual(["ai.permissionReset"]);
  expect(useSettings.getState()["ai.readImages"]).toBe("deny");
});

test("a change that cannot be stored leaves everything as it was", async () => {
  await start({ "ai.model": "local", "ai.readContents": "allow" }, status({ cloud }));
  const chosen = chooseModel("cloud");
  await settled();
  receive.message({ id: requests[0]?.id, error: { code: "diskFull" } });
  await chosen;
  expect(useSettings.getState()["ai.model"]).toBe("local");
  expect(useSettings.getState()["ai.readContents"]).toBe("allow");
  expect(notices()).not.toContain("ai.permissionReset");
});

test("nothing is said when nothing had to be asked again", async () => {
  await start({ "ai.model": "local" }, status({ cloud }));
  const chosen = chooseModel("cloud");
  await settled();
  expect(requests[0]?.params).toEqual({ values: { "ai.model": "cloud" } });
  receive.message({ id: requests[0]?.id, result: {} });
  await chosen;
  expect(notices()).toEqual([]);
});

test("a cloud model that is not set up is chosen once it has been", async () => {
  await start({ "ai.model": "local" }, status({}));
  const answered = async (saved: boolean) => {
    const chosen = chooseModel("cloud");
    await vi.waitFor(() => expect(useDialogs.getState().setup).not.toBeNull());
    expect(requests).toEqual([]);
    if (saved) useAi.setState({ status: status({ cloud }) });
    useDialogs.getState().setup?.close(saved);
    await settled();
    return chosen;
  };
  await answered(false);
  expect(requests).toEqual([]);
  expect(useSettings.getState()["ai.model"]).toBe("local");
  void answered(true);
  await vi.waitFor(() => expect(requests).toHaveLength(1));
  expect(requests[0]?.params).toEqual({ values: { "ai.model": "cloud" } });
});

test("going back to the local model keeps the permissions", async () => {
  await start({ "ai.model": "cloud", "ai.readContents": "allow" }, status({ cloud }));
  void chooseModel("local");
  await settled();
  expect(requests[0]?.params).toEqual({ values: { "ai.model": "local" } });
});
