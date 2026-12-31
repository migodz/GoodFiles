import type { McpClient } from "@goodfiles/contracts";

/**
 * Asks which folders an application may use. The result is what was chosen, at least one folder
 * unless the application is turned off, or `null` when the user left it as it was. The caller
 * stores it with `updateClient`.
 *
 * `null` until the design of the dialog is approved, which is shared with the one for an
 * application that asks to connect. As long as it is, nothing offers it, and an application
 * without folders can only be turned off.
 */
export const chooseFolders = null as ((client: McpClient) => Promise<string[] | null>) | null;
