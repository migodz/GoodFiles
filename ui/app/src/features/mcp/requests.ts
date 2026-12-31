// Requests of other applications: what waits in this window, and what the user answers.
import type { ErrorInfo, McpApproval, McpDecision } from "@goodfiles/contracts";
import { PlugsConnected } from "@phosphor-icons/react";
import type { ComponentType } from "react";
import { create } from "zustand";
import { call, HostError, on } from "../../core/bridge";
import { notify, showError } from "../../core/notice";
import * as queue from "./queue";
import { shortName } from "./texts";

interface State extends queue.Requests {
  /** Read with the first request. Most people never get one. */
  Dialog: ComponentType | null;
}

export const useRequests = create<State>(() => ({ ...queue.empty, Dialog: null }));
const { getState, setState } = useRequests;

const infoOf = (error: unknown): ErrorInfo =>
  error instanceof HostError ? error.info : { code: "internal" };

async function loadDialog(): Promise<void> {
  if (!getState().Dialog) setState({ Dialog: (await import("./request-dialog")).RequestDialog });
}

/** They say what became of a request that the user has seen. */
function tell(outcome: "expired" | "withdrawn" | "changed" | "unavailable", app: string): void {
  const text = {
    expired: "mcp.requestExpired",
    withdrawn: "mcp.requestWithdrawn",
    changed: "mcp.requestChanged",
    unavailable: "mcp.requestUnavailable",
  }[outcome];
  notify({ kind: "info", icon: PlugsConnected, text, values: { app: shortName(app) } });
}
const appOf = (id: string): string =>
  getState().waiting.find((each) => each.id === id)?.client.name ?? "";

/** Requests that ended while the list was being read, one set for each time. */
const reading = new Set<Set<string>>();

async function readRequests(): Promise<void> {
  const ended = new Set<string>();
  reading.add(ended);
  try {
    const { approvals } = await call("mcp.approvals");
    receive(queue.caughtUp(getState(), approvals, ended));
  } finally {
    reading.delete(ended);
  }
}

function receive(next: queue.Requests): void {
  setState(next);
  // So that the dialog is there when it is asked for. If that fails, it is tried again then.
  if (next.waiting.length > 0) loadDialog().catch(() => undefined);
}

/** For as long as the window is there. Returns what ends it. */
export function followRequests(): () => void {
  const stops = [
    on("mcp.approvalRequested", (approval: McpApproval) =>
      receive(queue.arrived(getState(), approval)),
    ),
    on("mcp.approvalClosed", (closing) => {
      for (const ended of reading) ended.add(closing.id);
      const app = appOf(closing.id);
      const [next, outcome] = queue.closed(getState(), closing);
      setState(next);
      if (outcome) tell(outcome, app);
    }),
  ];
  // Without the list, requests that arrive from now on are still shown.
  readRequests().catch(() => undefined);
  return () => {
    for (const stop of stops) stop();
  };
}

/**
 * Opens the dialog of a request, as soon as no other dialog is in the way. Also for a
 * notification of Windows, which can belong to a request that is over, or that this window has
 * not heard of yet.
 */
export async function openRequest(id: string): Promise<void> {
  try {
    if (!queue.has(getState(), id)) await readRequests();
    // The answer is on its way.
    if (id in getState().answering) return;
    await loadDialog();
  } catch (error) {
    showError(error);
    return;
  }
  if (queue.has(getState(), id)) setState(queue.wanted(getState(), id));
  else tell("unavailable", "");
}

/** Nothing is in the way any more. */
export function openWanted(): void {
  const { wanted } = getState();
  if (wanted !== null) setState(queue.opened(getState(), wanted));
}

/** Closes the dialog without an answer. The request is offered again after the others. */
export const postpone = (id: string): void => setState(queue.postponed(getState(), id));

/**
 * Sends the answer. What the host says to it decides, and not the news that it sends to all
 * windows. The result is an error that the dialog has to explain: a folder that is excluded.
 */
export async function answer(id: string, decision: McpDecision): Promise<ErrorInfo | null> {
  if (!queue.has(getState(), id) || id in getState().answering) return null;
  const app = appOf(id);
  setState(queue.answering(getState(), id));
  let error: ErrorInfo | null = null;
  try {
    await call("mcp.answer", { id, decision });
  } catch (reason) {
    error = infoOf(reason);
  }
  const [next, outcome] = queue.answered(getState(), id, error);
  setState(next);
  if (outcome === "changed" || outcome === "unavailable") tell(outcome, app);
  if (outcome !== "failed" || !error) return null;
  if (error.code === "excluded" && getState().shown === id) return error;
  showError(new HostError(error));
  return null;
}
