// Changes who receives what AI reads. What was allowed for one service does not count for
// another, so it is asked again before anything can reach the new one.
import type { CloudSetup } from "@goodfiles/contracts";
import { ShieldCheck } from "@phosphor-icons/react";
import { call } from "../../core/bridge";
import { notify } from "../../core/notice";
import { setSettings, useSettings } from "../../core/settings";
import { sameService } from "./consent";
import { receiveAiStatus, useAi } from "./status";

/** The settings that have to change, for storing them. */
export function permissionsToReset(): Record<string, "ask"> {
  const settings = useSettings.getState();
  const allowed = ["ai.readContents", "ai.readImages"].filter((key) => settings[key] === "allow");
  return Object.fromEntries(allowed.map((key) => [key, "ask"]));
}

export const tellReset = () =>
  notify({ kind: "info", icon: ShieldCheck, text: "ai.permissionReset" });

/** What one dialog has done so far. A second attempt still tells what the first one changed. */
export interface Attempts {
  reset: boolean;
}

/** `false` when the permissions could not be stored: then nothing else may change. */
async function resetPermissions(attempts: Attempts): Promise<boolean> {
  const { status } = useAi.getState();
  // Either of them can be behind.
  const isUsed = status?.place === "cloud" || useSettings.getState()["ai.model"] === "cloud";
  const values = isUsed ? permissionsToReset() : {};
  if (Object.keys(values).length === 0) return true;
  if (!(await setSettings(values))) return false;
  attempts.reset = true;
  return true;
}

/** Rejects with the error of the host. The permissions then stay as they are by now. */
export async function saveCloud(setup: CloudSetup, attempts: Attempts): Promise<boolean> {
  const cloud = useAi.getState().status?.cloud;
  const isNew = !cloud || !sameService(cloud, setup);
  if (isNew && !(await resetPermissions(attempts))) return false;
  receiveAiStatus(await call("ai.setCloud", setup));
  if (attempts.reset) tellReset();
  return true;
}

/** As `saveCloud`. */
export async function removeCloud(attempts: Attempts): Promise<boolean> {
  if (!(await resetPermissions(attempts))) return false;
  receiveAiStatus(await call("ai.removeCloud"));
  if (attempts.reset) tellReset();
  return true;
}
