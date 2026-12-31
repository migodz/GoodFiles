// Answers of the host to requests, without a model. The checks are those of the real one, written
// anew, so that they notice when the interface decides something else.
import type { AiRequest, AiStatus, AskParams, ItemRef, ReadCategory } from "@goodfiles/contracts";
import { HostError } from "../../core/bridge";
import type { MockHandlers } from "../../core/mock";
import { showError } from "../../core/notice";
import { useSettings } from "../../core/settings";
import { sampleSettings } from "../settings/mock";
import { type About, type Answer, openAiSession } from "./ask";
import { openCloudSetup } from "./dialogs";

const settings: Record<ReadCategory, string> = {
  names: "ai.readNames",
  contents: "ai.readContents",
  images: "ai.readImages",
};
const required = (kind: AiRequest["kind"], pictures: boolean): ReadCategory[] => {
  if (kind === "interpret") return [];
  if (kind === "findSimilar") return pictures ? ["names", "images"] : ["names"];
  const reads = ["summarise", "translate", "extractTables", "transcribe"].includes(kind);
  return reads ? ["names", "contents"] : ["names"];
};

const received: AskParams[] = [];
let last = 0;
let status: () => AiStatus;
/** Fails the next request, as if something had changed on its way. */
let next: "modelChanged" | "consentRequired" | null = null;

export const sampleRequests = {
  follow(read: () => AiStatus): void {
    status = read;
  },
  handlers: {
    "ai.ask": (params) => {
      received.push(params);
      const { request, allowed, service } = params;
      const { enabled, place, local, cloud } = status();
      const failing = next;
      next = null;
      if (!enabled) throw new HostError({ code: "unavailable" });
      if (place === "local" ? local.state !== "installed" : !cloud) {
        throw new HostError({ code: "modelMissing" });
      }
      const chosen = place === "cloud" ? (cloud?.baseUrl ?? null) : null;
      if (failing || service !== chosen) {
        throw new HostError({ code: failing ?? "modelChanged" });
      }
      const item = "item" in request ? request.item : null;
      const pictures = item?.kind === "path" && /\.(jpg|png|webp)$/.test(item.path);
      for (const each of required(request.kind, pictures)) {
        const permission =
          sampleSettings.read(settings[each]) ?? useSettings.getState()[settings[each]];
        if (permission === "deny") throw new HostError({ code: "notAllowed" });
        if (permission === "ask" && !allowed.includes(each)) {
          throw new HostError({ code: "consentRequired" });
        }
      }
      last += 1;
      return { task: last };
    },
    "ai.cancel": () => ({}),
  } satisfies MockHandlers,
};

const file = (name: string): ItemRef => ({ kind: "path", path: `D:\\工作\\${name}` });
const pictures = Array.from({ length: 10 }, (_, at) => file(`IMG_40${21 + at}.jpg`));
const folder = "D:\\工作";

/** Requests as the pages will send them, by the name of what the dialog asks for. */
const requests: Record<string, [AiRequest, About]> = {
  images: [
    { kind: "rename", items: pictures, instruction: "", rules: null },
    { items: { images: 10 } },
  ],
  contents: [{ kind: "summarise", item: file("合同.docx") }, { items: { files: 1 } }],
  mixed: [
    { kind: "organise", folder, items: [], instruction: "" },
    { items: { images: 10, files: 14, folders: 2 } },
  ],
  /** A folder that is not open, so nobody knows how much it holds. */
  folder: [{ kind: "organise", folder, items: [], instruction: "" }, { items: null }],
  similar: [
    { kind: "findSimilar", item: file("湖湾.jpg"), within: null },
    { items: { images: 1 } },
  ],
  search: [
    { kind: "find", description: "上周的合同", within: null, conditions: null },
    { items: null },
  ],
};

const session = openAiSession();
const ask = (name: string, change: Partial<About> = {}): Promise<Answer> => {
  const found = requests[name];
  if (!found) throw new Error(`There is no request ${name}`);
  return session.ask(found[0], { ...found[1], ...change });
};

/** For the tests, as long as no page sends requests. */
Object.assign(globalThis, {
  sampleAi: {
    ask,
    close: session.close,
    received,
    fail(code: typeof next) {
      next = code;
    },
  },
});

/** Opens a dialog as soon as the window is there, for looking at it. */
export function openFirst(name: string): void {
  const stop = useSettings.subscribe((all) => {
    if (!all["ai.enabled"]) return;
    stop();
    if (name === "setup") void openCloudSetup().catch(showError);
    else void ask(name);
  });
}
