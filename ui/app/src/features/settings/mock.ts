import { HostError } from "../../core/bridge";
import type { MockHandlers } from "../../core/mock";
import { startParams } from "../../core/params";

/** Settings of features that may not be there yet, to see the page as a whole. */
const everySetting = {
  "folder.density": "comfortable",
  "folder.folderIcons": "contents",
  "frame.textSize": 0,
};

const STORED = "settings";
const stored = (): Record<string, unknown> => JSON.parse(sessionStorage.getItem(STORED) ?? "{}");

export default {
  "settings.get": () => ({
    values: { ...(startParams.state === "every-setting" && everySetting), ...stored() },
  }),
  // Kept until the tab of the browser is closed, so that a reload works like a new start.
  "settings.set": ({ values }) => {
    if (startParams.state === "disk-full") throw new HostError({ code: "diskFull" });
    sessionStorage.setItem(STORED, JSON.stringify({ ...stored(), ...values }));
    return {};
  },
} satisfies MockHandlers;
