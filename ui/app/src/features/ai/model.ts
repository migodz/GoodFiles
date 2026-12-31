import type { LocalModel, ModelPlace } from "@goodfiles/contracts";
import type { Translator } from "@goodfiles/i18n";
import { setSettings, useSettings } from "../../core/settings";
import { permissionsToReset, tellReset } from "./cloud";
import { openCloudSetup } from "./dialogs";
import { useAi } from "./status";

/** One that is not set up is only chosen once the dialog for it has saved something. */
export async function chooseModel(place: ModelPlace): Promise<void> {
  if (useSettings.getState()["ai.model"] === place) return;
  if (place === "cloud" && !useAi.getState().status?.cloud && !(await openCloudSetup())) return;
  const reset = place === "cloud" ? permissionsToReset() : {};
  // Together: at no time is the cloud model chosen with what was allowed for this device.
  const stored = await setSettings({ "ai.model": place, ...reset });
  if (stored && Object.keys(reset).length > 0) tellReset();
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
