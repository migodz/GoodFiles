import type { AiStatus, CloudSetup, ErrorCode, LocalModel } from "@goodfiles/contracts";
import { HostError } from "../../core/bridge";
import type { MockHandlers, MockHost } from "../../core/mock";
import { startParams } from "../../core/params";
import { sampleSettings } from "../settings/mock";
import { openFirst, sampleRequests } from "./mock-ask";

const GB = 1024 ** 3;
const totalBytes = 4.2 * GB;
const doneBytes = 1.3 * GB;
const installed: LocalModel = { state: "installed", bytes: totalBytes };
const missing: LocalModel = { state: "notInstalled", downloadBytes: totalBytes };
const outdated: LocalModel = { state: "outdated", bytes: totalBytes, downloadBytes: 0.6 * GB };
const failed = (code: "network" | "diskFull" | "corrupt", done = doneBytes): LocalModel => ({
  state: "failed",
  error: { code },
  doneBytes: done,
  totalBytes,
});

const providers: AiStatus["providers"] = [
  {
    id: "anthropic",
    name: "Anthropic",
    baseUrl: "https://api.anthropic.com",
    models: ["claude-sonnet-5-6", "claude-opus-5-6", "claude-haiku-5-5"],
  },
  {
    id: "sample",
    name: "Sample Cloud",
    baseUrl: "https://api.example.com/v1",
    models: ["sample-large", "sample-small"],
  },
  { id: "other", name: "", baseUrl: "", models: [] },
];
const cloud: AiStatus["cloud"] = {
  provider: "anthropic",
  providerName: "Anthropic",
  baseUrl: "https://api.anthropic.com",
  model: "claude-sonnet-5-6",
};

interface Sample {
  local?: LocalModel;
  cloud?: AiStatus["cloud"];
  settings?: Record<string, unknown>;
}

const on = { "ai.enabled": true };
const byCloud = { ...on, "ai.model": "cloud" };
const samples: Record<string, Sample> = {
  "ai-ready": { local: installed, settings: on },
  "ai-off": { local: installed },
  "ai-missing": { settings: on },
  "ai-downloading": { local: { state: "downloading", doneBytes, totalBytes }, settings: on },
  "ai-paused": { local: { state: "paused", doneBytes, totalBytes }, settings: on },
  "ai-verifying": { local: { state: "verifying" }, settings: on },
  "ai-outdated": { local: outdated, settings: on },
  "ai-failed": { local: failed("network"), settings: on },
  "ai-no-space": { local: failed("diskFull"), settings: on },
  "ai-damaged": { local: failed("corrupt", 0), settings: on },
  "ai-cloud": { local: missing, cloud, settings: byCloud },
  "ai-cloud-missing": { local: installed, settings: byCloud },
  /** The local model is chosen and may read everything, and a cloud model is set up. */
  "ai-allowed": {
    local: installed,
    cloud,
    settings: { ...on, "ai.readContents": "allow", "ai.readImages": "allow" },
  },
  /** The same with the cloud model. */
  "ai-cloud-allowed": {
    local: installed,
    cloud,
    settings: { ...byCloud, "ai.readContents": "allow", "ai.readImages": "allow" },
  },
  "ai-unavailable": { settings: on },
  "ai-refuses": { local: installed, settings: on },
  "apps-cloud": { cloud, settings: byCloud },
};
// `ai-cloud_find` shows a dialog on top of `ai-cloud`.
const [state = "", first] = (startParams.state ?? "").split("_");
const sample = samples[state] ?? {};
if (first) openFirst(first);
sampleSettings.add(sample.settings ?? {});

let setUp = sample.cloud ?? null;
let local = sample.local ?? missing;
/** What a cancelled download goes back to. */
let before = local.state === "outdated" ? local : missing;
let timer: ReturnType<typeof setInterval> | undefined;

const status = (): AiStatus => ({
  enabled: sampleSettings.read("ai.enabled") === true,
  place: sampleSettings.read("ai.model") === "cloud" ? "cloud" : "local",
  local,
  cloud: setUp,
  providers,
});
const change = (host: MockHost, next: LocalModel): Record<string, never> => {
  clearInterval(timer);
  local = next;
  host.emit("ai.statusChanged", status());
  return {};
};
const refuses = () => {
  if (state === "ai-refuses") throw new HostError({ code: "inUse" });
};
const pause = (host: MockHost) =>
  local.state === "downloading" ? change(host, { ...local, state: "paused" }) : {};

sampleSettings.follow((_, host) => {
  if (!sampleSettings.read("ai.enabled")) pause(host);
  host.emit("ai.statusChanged", status());
});

/** What is downloaded in a tenth of a second. */
const STEP = totalBytes / 30;

const originOf = (address: string) => URL.parse(address)?.origin;
/** Fails for some addresses and keys. The key itself is not kept. */
const check = ({ provider, baseUrl, apiKey }: CloudSetup) => {
  const isStored = setUp?.provider === provider && originOf(setUp.baseUrl) === originOf(baseUrl);
  if (apiKey === "wrong" || (apiKey === null && !isStored)) {
    throw new HostError({ code: "unauthorized" });
  }
  const [, code] = /\/\/(network|rateLimited|quotaExceeded|internal)\./.exec(baseUrl) ?? [];
  if (code) throw new HostError({ code: code as ErrorCode });
};

sampleRequests.follow(status);

export default {
  ...sampleRequests.handlers,
  "ai.testCloud": async (setup) => {
    // Never ends: that is for looking at it.
    if (setup.baseUrl.includes("//slow.")) await new Promise(() => undefined);
    check(setup);
    const known = providers.find(({ id }) => id === setup.provider);
    return { models: known?.models.length ? [...known.models, `${setup.provider}-next`] : [] };
  },
  "ai.setCloud": (setup, host) => {
    check(setup);
    const { provider, baseUrl, model } = setup;
    const name = providers.find(({ id }) => id === provider)?.name;
    setUp = { provider, providerName: name || new URL(baseUrl).host, baseUrl, model };
    host.emit("ai.statusChanged", status());
    return status();
  },
  "ai.removeCloud": (_, host) => {
    refuses();
    setUp = null;
    host.emit("ai.statusChanged", status());
    return status();
  },
  "ai.status": () => {
    if (state === "ai-unavailable") throw new HostError({ code: "internal" });
    return status();
  },
  "ai.installLocal": (_, host) => {
    if (local.state === "outdated") before = local;
    let done = "doneBytes" in local ? local.doneBytes : 0;
    change(host, { state: "downloading", doneBytes: done, totalBytes });
    timer = setInterval(() => {
      done += STEP;
      if (done < totalBytes) {
        local = { state: "downloading", doneBytes: done, totalBytes };
        host.emit("ai.statusChanged", status());
        return;
      }
      change(host, { state: "verifying" });
      timer = setInterval(() => change(host, installed), 600);
    }, 100);
    return {};
  },
  "ai.pauseLocal": (_, host) => pause(host),
  "ai.cancelLocal": (_, host) => change(host, before),
  "ai.removeLocal": (_, host) => {
    refuses();
    before = missing;
    return change(host, missing);
  },
} satisfies MockHandlers;
