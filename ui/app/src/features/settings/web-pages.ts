import { call } from "../../core/bridge";
import { inHost } from "../../core/host";
import { notify } from "../../core/notice";

const REPOSITORY = "https://github.com/migodz/GoodFiles";

export const webPages = {
  releaseNotes: `${REPOSITORY}/releases`,
  help: `${REPOSITORY}#readme`,
  feedback: `${REPOSITORY}/issues`,
} as const;

/** Shows a page in the browser that the person uses. */
export function openWebPage(address: string): void {
  if (!inHost) {
    window.open(address, "_blank", "noreferrer");
    return;
  }
  // The host has no command for this yet, and opens no windows for the interface.
  notify({
    id: "web-page",
    kind: "error",
    text: "settings.about.linkNotOpened",
    action: {
      text: "settings.about.copyLink",
      run: async () => {
        await call("shell.setClipboardText", { text: address });
        notify({ id: "web-page", kind: "success", text: "settings.about.linkCopied" });
      },
    },
  });
}
