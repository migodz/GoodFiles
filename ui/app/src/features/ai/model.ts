import type { AiStatus, CloudModel, LocalModel, ModelPlace } from "@goodfiles/contracts";
import type { Translator } from "@goodfiles/i18n";
import { ShieldCheck } from "@phosphor-icons/react";
import { notify } from "../../core/notice";
import { setSettings, useSettings } from "../../core/settings";
import { openCloudSetup } from "./cloud-setup";
import { useAi } from "./status";

/** What was allowed for the model on this device is asked again before anything leaves it. */
const RESET = ["ai.readContents", "ai.readImages"];

export async function chooseModel(place: ModelPlace): Promise<void> {
  if (useSettings.getState()["ai.model"] === place) return;
  if (place === "cloud" && !useAi.getState().status?.cloud) {
    if (!openCloudSetup || !(await openCloudSetup())) return;
  }
  const settings = useSettings.getState();
  const reset = place === "cloud" ? RESET.filter((key) => settings[key] === "allow") : [];
  const stored = await setSettings({
    "ai.model": place,
    ...Object.fromEntries(reset.map((key) => [key, "ask"])),
  });
  if (stored && reset.length > 0) {
    notify({ kind: "info", icon: ShieldCheck, text: "ai.permissionReset" });
  }
}

/** In English a unit that both have is only said once: `1.2 of 4.2 GB`. */
function amounts(done: number, total: number, { bytes, locale }: Translator) {
  const [whole, part] = [bytes(total), bytes(done)];
  const [amount = part, unit] = part.split(/\s/);
  const once = locale === "en" && unit === whole.split(/\s/)[1];
  return { done: once ? amount : part, total: whole };
}

export function localText(local: LocalModel, text: Translator): string {
  const message = `ai.local.${local.state}`;
  switch (local.state) {
    case "notInstalled":
    case "outdated":
      return text.t(message, { size: text.bytes(local.downloadBytes) });
    case "installed":
      return text.t(message, { size: text.bytes(local.bytes) });
    case "verifying":
      return text.t(message);
    default:
      return text.t(message, amounts(local.doneBytes, local.totalBytes, text));
  }
}

/** Message with the reason why a download has ended early. */
export function failureOf(local: LocalModel | undefined): string | null {
  if (local?.state !== "failed") return null;
  if (local.error.code === "diskFull") return "ai.local.noSpace";
  if (local.error.code === "corrupt") return "ai.local.damaged";
  return "ai.local.interrupted";
}

const serverOf = (address: string | undefined): string | null =>
  address && URL.canParse(address) ? new URL(address).host : null;

/** The service that really receives the data, also when the address of a known one was changed. */
export function serviceName(
  { provider, providerName, baseUrl }: CloudModel,
  providers: AiStatus["providers"],
): string {
  const suggested = serverOf(providers.find(({ id }) => id === provider)?.baseUrl);
  const server = serverOf(baseUrl);
  return suggested && server && suggested !== server ? server : providerName;
}
