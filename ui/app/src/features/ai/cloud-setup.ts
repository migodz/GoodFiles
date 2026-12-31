/**
 * Opens the dialog that sets up the cloud model, and tells whether something was saved. The
 * dialog stores the setup with `ai.setCloud`; see "读取权限" in docs/design/screens/ai.md for what
 * it does with the permissions before.
 *
 * `null` until the design of the dialog is approved. As long as it is, nothing offers it, and a
 * cloud model that is not set up cannot be chosen.
 */
export const openCloudSetup = null as (() => Promise<boolean>) | null;
