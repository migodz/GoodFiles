// What AI and connected applications can see. Both can be missing altogether.
import type { AiStatus, McpStatus } from "@goodfiles/contracts";
import { useCallback, useEffect, useRef, useState } from "react";
import { call, HostError, on } from "../../core/bridge";

interface Source<T> {
  read: () => Promise<T>;
  follow: (changed: (now: T) => void) => () => void;
}

interface Answer<T> {
  /** `undefined` until there is an answer, `null` when the feature is not there. */
  now?: T | null | undefined;
  /** Message that says why it could not be read. Stays while that is tried again. */
  reason?: string | undefined;
  read: () => Promise<void>;
}

/** Any other failure says nothing about what the feature does. */
const isMissing = (code: string) =>
  code === "unknownCommand" || (__MOCK__ && code === "unavailable");

function useAnswer<T>({ read, follow }: Source<T>): Answer<T> {
  const [answer, setAnswer] = useState<Omit<Answer<T>, "read">>({});
  /** Another number when an answer that is still to come is older than what is known. */
  const turn = useRef(0);
  const ask = useCallback(async () => {
    turn.current += 1;
    const own = turn.current;
    const show = (found: Omit<Answer<T>, "read">) => own === turn.current && setAnswer(found);
    try {
      show({ now: await read() });
    } catch (error) {
      const code = error instanceof HostError ? error.info.code : "internal";
      show(isMissing(code) ? { now: null } : { reason: `error.${code}` });
    }
  }, [read]);
  useEffect(() => {
    const stop = follow((now) => {
      turn.current += 1;
      setAnswer({ now });
    });
    void ask();
    return () => {
      turn.current += 1;
      stop();
    };
  }, [ask, follow]);
  return { ...answer, read: ask };
}

const ai: Source<AiStatus> = {
  read: () => call("ai.status"),
  follow: (changed) => on("ai.statusChanged", changed),
};
const mcp: Source<McpStatus> = {
  read: () => call("mcp.status"),
  follow: (changed) => on("mcp.statusChanged", changed),
};

export const useAiStatus = () => useAnswer(ai);
export const useMcpStatus = () => useAnswer(mcp);

/** Whether contents of files can leave this device. */
export const usesCloud = (status: AiStatus): boolean => status.enabled && status.cloudConfigured;

/** How many applications can see files now. */
export const connectedApps = (status: McpStatus): number =>
  status.enabled ? status.clients.length : 0;
