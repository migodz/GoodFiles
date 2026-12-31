import type { McpClient } from "@goodfiles/contracts";
import { create } from "zustand";

interface Asked {
  client: McpClient;
  answer: (folders: string[] | null) => void;
}

/** What the dialog shows, see `folder-access-dialog.tsx`. */
export const useFolderAccess = create<{ asked: Asked | null }>(() => ({ asked: null }));

/**
 * Asks which folders an application may use. The result is what was chosen, at least one folder
 * unless the application is turned off, or `null` when the user left it as it was. The caller
 * stores it with `updateClient`. `client.access` is the permission that it will have.
 */
export const chooseFolders = (client: McpClient): Promise<string[] | null> =>
  new Promise((resolve) => {
    useFolderAccess.getState().asked?.answer(null);
    const answer = (folders: string[] | null) => {
      useFolderAccess.setState({ asked: null });
      resolve(folders);
    };
    useFolderAccess.setState({ asked: { client, answer } });
  });
