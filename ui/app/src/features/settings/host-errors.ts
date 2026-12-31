import type { ErrorCode } from "@goodfiles/contracts";
import { HostError } from "../../core/bridge";

export const codeOf = (error: unknown): ErrorCode =>
  error instanceof HostError ? error.info.code : "internal";

/** The host cannot do it at all, so there is no use in trying again. */
export const isMissing = (error: unknown): boolean =>
  ["unavailable", "unknownCommand"].includes(codeOf(error));
