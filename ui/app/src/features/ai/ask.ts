// How pages start a command of AI. The user decides here what may be read; the host checks it
// again and has the last word.
import type { AiRequest, AiStatus, ReadCategory, TaskId } from "@goodfiles/contracts";
import { call, HostError } from "../../core/bridge";
import { useEnvironment } from "../../core/environment";
import { setSettings, useSettings } from "../../core/settings";
import {
  covers,
  deniedOf,
  type Grant,
  type Items,
  type Needs,
  needsOf,
  type Permission,
  type Permissions,
  questionOf,
  receiverOf,
  settingOf,
  subjectOf,
  usedBy,
} from "./consent";
import { askConsent } from "./dialogs";
import { deniedProblem, modelProblem, type Problem, problemOf } from "./problem";
import { readAiStatus, useAi } from "./status";

export type Answer =
  /** Listen to `ai.progress` right away: the results follow this answer. */
  | { kind: "started"; task: TaskId }
  /** The user does not allow it. The page stays as it was. */
  | { kind: "refused" }
  /** The page shows it, with its action. */
  | { kind: "problem"; problem: Problem }
  /** AI was turned off: the page closes. */
  | { kind: "off" }
  /**
   * Another model was chosen in the meantime, and nothing was read. Only for a request that
   * asks no question: the user starts it again.
   */
  | { kind: "modelChanged" }
  /** An automatic request that needs a question. The page offers a button instead. */
  | { kind: "needsConsent" }
  /** A newer request took its place, or the page closed. */
  | { kind: "cancelled" };

export interface About {
  /** What is selected, or `null` while nobody knows it, as for a folder that is not open. */
  items: Items | null;
  /** The user did not ask for it, so it opens no dialog. */
  automatic?: boolean;
}

export interface AiSession {
  /** A newer request takes the place of one that has not started yet. */
  ask(request: AiRequest, about: About): Promise<Answer>;
  /** Ends the wait for an answer, and what was allowed once. Tasks go on. */
  close(): void;
}

/** One for each page or panel, as long as it is open: that is how long "once" lasts. */
export function openAiSession(): AiSession {
  let grant: Grant | null = null;
  let current: AbortController | null = null;
  return {
    ask(request, about) {
      current?.abort();
      current = new AbortController();
      const { signal } = current;
      const memory = {
        read: () => grant,
        write: (next: Grant | null) => {
          if (!signal.aborted) grant = next;
        },
      };
      return start(request, about, memory, signal).catch((error) => failed(error, null));
    },
    close() {
      current?.abort();
      grant = null;
    },
  };
}

interface Memory {
  read: () => Grant | null;
  write: (grant: Grant | null) => void;
}

const permissionsNow = (): Permissions => {
  const settings = useSettings.getState();
  const read = (each: ReadCategory) => settings[settingOf[each]] as Permission;
  return { names: read("names"), contents: read("contents"), images: read("images") };
};

const failed = (error: unknown, status: AiStatus | null): Answer => {
  const info = error instanceof HostError ? error.info : { code: "internal" as const };
  const text = useEnvironment.getState().translator;
  return { kind: "problem", problem: problemOf(info, status, text) };
};

/** When the host refuses what the settings here do not forbid, they are behind. */
const denied = (needs: Needs): Answer => {
  const category = deniedOf(needs, permissionsNow()) ?? needs.required.at(-1) ?? "names";
  return { kind: "problem", problem: deniedProblem(category) };
};

async function start(
  request: AiRequest,
  { items, automatic = false }: About,
  memory: Memory,
  signal: AbortSignal,
): Promise<Answer> {
  const needs = needsOf(request.kind, items);
  /** The model has changed, or the settings here are behind: nothing counts but a new answer. */
  let anew = false;
  if (!useAi.getState().status) await readAiStatus();
  for (;;) {
    if (signal.aborted) return { kind: "cancelled" };
    const { status } = useAi.getState();
    if (!status) return failed(null, null);
    if (!status.enabled) return { kind: "off" };
    const { translator } = useEnvironment.getState();
    const missing = modelProblem(status, translator);
    if (missing) return { kind: "problem", problem: missing };

    const permissions = permissionsNow();
    if (deniedOf(needs, permissions)) return denied(needs);
    const used = usedBy(needs, permissions);
    const asked = anew ? used : used.filter((each) => permissions[each] === "ask");
    const wanted: Grant = {
      subject: subjectOf(request),
      service: receiverOf(status),
      used,
      asked,
    };
    const before = memory.read();
    let always = false;
    if (asked.length > 0 && !(before && covers(before, wanted))) {
      if (automatic) return { kind: "needsConsent" };
      const text = questionOf(request.kind, asked, items, status);
      const decision = await askConsent({ ...text, again: anew }, signal);
      if (decision === null) return { kind: "cancelled" };
      if (decision === "deny") return { kind: "refused" };
      memory.write(wanted);
      always = decision === "always";
    }

    try {
      const { task } = await call("ai.ask", {
        request,
        allowed: asked,
        // As it was when the user saw it, also if it has changed since.
        service: status.place === "cloud" ? (status.cloud?.baseUrl ?? null) : null,
        language: translator.locale,
      });
      // Another service may have been chosen since, which this was not said about.
      const now = useAi.getState().status;
      if (always && now && receiverOf(now) === wanted.service) {
        void setSettings(Object.fromEntries(asked.map((each) => [settingOf[each], "allow"])));
      }
      if (!signal.aborted) return { kind: "started", task };
      call("ai.cancel", { task }).catch(() => undefined);
      return { kind: "cancelled" };
    } catch (error) {
      if (signal.aborted) return { kind: "cancelled" };
      const code = error instanceof HostError ? error.info.code : "internal";
      if (code === "cancelled") return { kind: "cancelled" };
      if (code === "notAllowed") return denied(needs);
      if (code === "modelChanged") {
        memory.write(null);
        await readAiStatus();
        if (asksNothing(needs) || automatic) return { kind: "modelChanged" };
        anew = true;
      } else if (code === "consentRequired" && asked.length < used.length) {
        memory.write(null);
        if (automatic) return { kind: "needsConsent" };
        anew = true;
      } else {
        if (code === "unavailable" || code === "modelMissing") await readAiStatus();
        const { status: known } = useAi.getState();
        return known?.enabled === false ? { kind: "off" } : failed(error, known);
      }
    }
  }
}

const asksNothing = ({ required, optional }: Needs): boolean =>
  required.length + optional.length === 0;

/** Why a command is offered but not available, for its entry in a menu; `null` when it is. */
export function deniedReason(kind: AiRequest["kind"], items: Items | null): string | null {
  const category = deniedOf(needsOf(kind, items), permissionsNow());
  return category && `ai.denied.${category}`;
}
