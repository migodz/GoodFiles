// The server for other applications as the host sees it, and what each of them may do.
import type { McpAccess, McpClient, McpStatus } from "@goodfiles/contracts";
import { create } from "zustand";
import { call, HostError, on } from "../../core/bridge";
import { showError } from "../../core/notice";
import { oneAtATime } from "../settings/one-at-a-time";

type Change = Partial<Pick<McpClient, "access" | "folders">>;

interface State {
  status: McpStatus | null;
  /** What is being changed for each application, and shown already. */
  changing: Readonly<Record<string, Change>>;
  /** Message that says why the status could not be read. */
  unavailable: string | false;
}

export const useMcp = create<State>(() => ({ status: null, changing: {}, unavailable: false }));
const { getState, setState } = useMcp;

let news = 0;
export const receive = (status: McpStatus): void => {
  news += 1;
  setState({ status, unavailable: false });
};

// For as long as the application runs, once a page has needed it.
on("mcp.statusChanged", receive);

export async function readMcpStatus(): Promise<void> {
  const before = news;
  try {
    const status = await call("mcp.status");
    // What has arrived in the meantime is newer.
    if (news === before) receive(status);
  } catch (error) {
    // What was known before is still the best answer.
    if (getState().status) return;
    const code = error instanceof HostError ? error.info.code : "internal";
    setState({ unavailable: `error.${code}` });
  }
}

/** Each change sends access and folders, so it has to know what became of the one before. */
const next = oneAtATime();

export function updateClient(id: string, change: Change): Promise<void> {
  const own = { ...getState().changing[id], ...change };
  setState(({ changing }) => ({ changing: { ...changing, [id]: own } }));
  return next(async () => {
    const client = getState().status?.clients.find((each) => each.id === id);
    try {
      if (client) {
        const { access, folders }: { access: McpAccess; folders: string[] } = client;
        receive(await call("mcp.updateClient", { id, access, folders, ...change }));
      }
    } catch (error) {
      showError(error, "notice.settingNotSaved");
    }
    // A newer change of it stays on screen until it is answered itself.
    if (getState().changing[id] !== own) return;
    setState(({ changing: { [id]: _, ...others } }) => ({ changing: others }));
  });
}
