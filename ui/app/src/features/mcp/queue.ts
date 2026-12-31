// Requests that wait for the user, in this window. Everything that can happen to them is a
// function here; `requests.ts` keeps the state and talks to the host.
import type { ErrorInfo, McpApproval, McpApprovalClosed } from "@goodfiles/contracts";

export interface Requests {
  /** In the order in which they are offered. */
  waiting: readonly McpApproval[];
  /** Its dialog is open. */
  shown: string | null;
  /** The user has asked for its dialog, which opens as soon as nothing is in the way. */
  wanted: string | null;
  /** Answers on their way. `true` once the host has said that the request is over. */
  answering: Readonly<Record<string, boolean>>;
}

export const empty: Requests = { waiting: [], shown: null, wanted: null, answering: {} };

export const has = ({ waiting }: Requests, id: string): boolean =>
  waiting.some((each) => each.id === id);

export function arrived(state: Requests, approval: McpApproval): Requests {
  return has(state, approval.id) ? state : { ...state, waiting: [...state.waiting, approval] };
}

/** `ended`: those that were closed since the host was asked for the list. */
export function caughtUp(
  state: Requests,
  read: readonly McpApproval[],
  ended: ReadonlySet<string>,
): Requests {
  const older = read.filter(({ id }) => !has(state, id) && !ended.has(id));
  return older.length > 0 ? { ...state, waiting: [...older, ...state.waiting] } : state;
}

/** The one to offer now, if any. */
export const nextOf = ({ waiting, shown, wanted: asked, answering: sent }: Requests) =>
  shown === null && asked === null ? waiting.find(({ id }) => !(id in sent)) : undefined;

export const wanted = (state: Requests, id: string): Requests => ({ ...state, wanted: id });
export const opened = (state: Requests, id: string): Requests => ({
  ...state,
  shown: id,
  wanted: null,
});

/** Its dialog was closed without an answer. */
export function postponed(state: Requests, id: string): Requests {
  const own = state.waiting.filter((each) => each.id === id);
  const others = state.waiting.filter((each) => each.id !== id);
  return { ...state, shown: null, waiting: [...others, ...own] };
}

function without(state: Requests, id: string): Requests {
  const { [id]: _, ...rest } = state.answering;
  return {
    waiting: state.waiting.filter((each) => each.id !== id),
    shown: state.shown === id ? null : state.shown,
    wanted: state.wanted === id ? null : state.wanted,
    answering: rest,
  };
}

/** What the user is told about the end of a request, `null` for nothing. */
export function closed(
  state: Requests,
  { id, reason }: McpApprovalClosed,
): [Requests, "expired" | "withdrawn" | null] {
  if (!has(state, id)) return [state, null];
  if (id in state.answering) {
    return [{ ...state, answering: { ...state.answering, [id]: true } }, null];
  }
  const looking = state.shown === id || state.wanted === id;
  return [without(state, id), looking && reason !== "answered" ? reason : null];
}

export const answering = (state: Requests, id: string): Requests => ({
  ...state,
  answering: { ...state.answering, [id]: false },
});

/** `error` is what the host said, `null` when it took the answer. */
export function answered(
  state: Requests,
  id: string,
  error: ErrorInfo | null,
): [Requests, "changed" | "unavailable" | "failed" | null] {
  const over = without(state, id);
  if (!error) return [over, null];
  if (error.code === "changed") return [over, "changed"];
  // With a path it is about a folder that the user chose, and the request still waits.
  if (error.code === "notFound" && error.path === undefined) return [over, "unavailable"];
  if (state.answering[id]) return [over, "failed"];
  return [{ ...state, answering: over.answering }, "failed"];
}
