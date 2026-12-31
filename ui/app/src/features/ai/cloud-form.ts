// What is written in the dialog for the cloud model, and what follows from it.
import type { AiStatus, CloudSetup } from "@goodfiles/contracts";
import type { MessageValues } from "@goodfiles/i18n";
import { sameService } from "./consent";
import { serviceName } from "./service";

export interface CloudForm {
  /** `CloudProvider::id`. */
  provider: string;
  baseUrl: string;
  model: string;
  /** Only what was typed: a stored key never comes back from the host. */
  apiKey: string;
}

type Known = Pick<AiStatus, "cloud" | "providers">;

/** With what the provider suggests, and without a key, which belongs to the one before. */
export function suggestedBy(id: string, { providers }: Known): CloudForm {
  const provider = providers.find((each) => each.id === id);
  return {
    provider: id,
    baseUrl: provider?.baseUrl ?? "",
    model: provider?.models[0] ?? "",
    apiKey: "",
  };
}

export function formOf(status: Known): CloudForm {
  const { cloud, providers } = status;
  if (!cloud) return suggestedBy(providers[0]?.id ?? "", status);
  const { provider, baseUrl, model } = cloud;
  return { provider, baseUrl, model, apiKey: "" };
}

/** `stored` is the only one that stays when nothing is typed. */
export type KeyRule = "stored" | "required" | "optional";

export function keyRuleOf(form: CloudForm, { cloud, providers }: Known): KeyRule {
  if (cloud && sameService(cloud, form)) return "stored";
  const provider = providers.find(({ id }) => id === form.provider);
  return provider && provider.name === "" ? "optional" : "required";
}

/** Message below the field for the key. */
export function keyHintOf(form: CloudForm, status: Known): string {
  const rule = keyRuleOf(form, status);
  if (rule === "optional") return "ai.cloud.apiKeyOptional";
  // Who has not stored one yet does not enter it again.
  return rule === "required" && status.cloud
    ? "ai.cloud.apiKeyRequired"
    : "ai.cloud.apiKeyDescription";
}

/** What is sent to the host, or `null` while something is missing. */
export function setupOf(form: CloudForm, status: Known): CloudSetup | null {
  const [baseUrl, model, apiKey] = [form.baseUrl.trim(), form.model.trim(), form.apiKey.trim()];
  const rule = keyRuleOf({ ...form, baseUrl }, status);
  if (!baseUrl || !model || (rule === "required" && !apiKey)) return null;
  return {
    provider: form.provider,
    baseUrl,
    model,
    apiKey: apiKey || (rule === "stored" ? null : ""),
  };
}

export interface Failure {
  text: string;
  values?: MessageValues;
}

/** Why a test did not succeed. */
export function failureOfTest(code: string, form: CloudForm, status: Known): Failure {
  const values = { provider: serviceName(form, status.providers) };
  switch (code) {
    case "unauthorized":
      return { text: "ai.cloud.keyInvalid" };
    case "network":
      return { text: "ai.problem.unreachable", values };
    case "rateLimited":
      return { text: "ai.problem.rateLimited", values };
    case "quotaExceeded":
      return { text: "ai.problem.quota", values };
    default:
      return { text: "ai.cloud.testFailed" };
  }
}
