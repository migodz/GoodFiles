import { create } from "zustand";

/** Whether the dialog has been asked for, because it is not read before that. */
export const useAskedFor = create(() => ({ once: false }));
