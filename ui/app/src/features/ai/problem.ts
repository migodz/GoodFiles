// Why a command of AI did not start or ended early, and what can be done about it.
import type { AiStatus, ErrorInfo, ReadCategory } from "@goodfiles/contracts";
import type { MessageValues, Translator } from "@goodfiles/i18n";
import { call } from "../../core/bridge";
import { openSettings } from "../settings/store";
import { openCloudSetup } from "./dialogs";
import { failureOf } from "./model";
import { serviceName } from "./service";

export interface Problem {
  /** Message key. */
  text: string;
  values?: MessageValues;
  action?: {
    /** Message key. */
    text: string;
    /** `again` is up to the page: it repeats the command, which can ask for permission first. */
    run: "again" | (() => Promise<unknown>);
  };
}

const install = () => call("ai.installLocal");
const openAiSettings = () => openSettings("settings.ai");
const openExcluded = () => openSettings("settings.privacy", "settings.privacy.excluded.title");

type Run = NonNullable<Problem["action"]>["run"];
const problem = (name: string, run?: Run, values?: MessageValues): Problem => {
  const text = `ai.problem.${name}`;
  return {
    text,
    ...(values && { values }),
    ...(run && { action: { text: `${text}.action`, run } }),
  };
};

/** Names of the messages for `failureOf`, which the settings show in their own words. */
const downloads: Record<string, string> = {
  "ai.local.noSpace": "noSpace",
  "ai.local.damaged": "damaged",
  "ai.local.interrupted": "downloadFailed",
};

/** Why the chosen model cannot be used, or `null` when it can. */
export function modelProblem(status: AiStatus, text: Translator): Problem | null {
  const { place, local, cloud } = status;
  if (place === "cloud") return cloud ? null : problem("cloudNotConfigured", openCloudSetup);
  switch (local.state) {
    case "installed":
      return null;
    case "notInstalled":
      return problem("notInstalled", install, { size: text.bytes(local.downloadBytes) });
    case "outdated":
      return problem("outdated", install, { size: text.bytes(local.downloadBytes) });
    case "verifying":
      return problem("verifying", openAiSettings);
    case "failed":
      return problem(downloads[failureOf(local) ?? ""] ?? "downloadFailed", install);
    default: {
      const done = local.totalBytes > 0 ? local.doneBytes / local.totalBytes : 0;
      const run = local.state === "paused" ? install : openAiSettings;
      return problem(local.state, run, { percent: text.percent(done) });
    }
  }
}

export const deniedProblem = (category: ReadCategory): Problem => ({
  text: `ai.denied.${category}`,
  action: { text: "ai.openSettings", run: openAiSettings },
});

/**
 * For the errors of `ai.ask` and those that a task ends with. What is no error to the user,
 * such as `cancelled` or `consentRequired`, is handled before.
 */
export function problemOf({ code }: ErrorInfo, status: AiStatus | null, text: Translator): Problem {
  const cloud = status?.place === "cloud" ? status.cloud : null;
  const provider = cloud && status ? serviceName(cloud, status.providers) : "";
  switch (code) {
    case "modelMissing":
      return (status && modelProblem(status, text)) ?? problem("failed", "again");
    case "outOfMemory":
      return problem("loadFailed", "again");
    case "modelUnsupported":
      return problem("unsupported", openAiSettings);
    case "unauthorized":
      return problem("keyInvalid", openAiSettings);
    case "excluded":
      return problem("excluded", openExcluded);
    case "planExpired":
      return problem("planExpired", "again");
    case "network":
      if (provider) return problem("unreachable", "again", { provider });
      break;
    case "rateLimited":
      if (provider) return problem("rateLimited", "again", { provider });
      break;
    case "quotaExceeded":
      if (provider) return problem("quota", undefined, { provider });
      break;
  }
  return problem("failed", "again");
}
