// What AI and connected applications can see. Both can be missing altogether.
import type { AiStatus, McpStatus } from "@goodfiles/contracts";
import { useEffect, useState } from "react";
import { call, on } from "../../core/bridge";

interface Source<T> {
  read: () => Promise<T>;
  follow: (changed: (now: T) => void) => () => void;
}

/** `undefined` until there is an answer, `null` when the feature is not there. */
function useAnswer<T>({ read, follow }: Source<T>): T | null | undefined {
  const [answer, setAnswer] = useState<T | null>();
  useEffect(() => {
    let done = false;
    const stop = follow((now) => {
      done = true;
      setAnswer(now);
    });
    const first = (now: T | null) => done || setAnswer(now);
    read().then(first, () => first(null));
    return () => {
      done = true;
      stop();
    };
  }, [read, follow]);
  return answer;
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
export const usesCloud = ({ enabled, place, cloud }: AiStatus): boolean =>
  enabled && place === "cloud" && cloud !== null;

/** How many applications can see files now. */
export const connectedApps = (status: McpStatus): number =>
  status.enabled
    ? status.clients.filter(({ access, folders }) => access !== "disabled" && folders.length > 0)
        .length
    : 0;
