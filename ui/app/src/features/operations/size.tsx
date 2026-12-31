import type { Measured } from "@goodfiles/contracts";
import { tip } from "@goodfiles/kit";
import { useText } from "../../core/environment";

interface Props {
  of: Pick<Measured, "bytes" | "unreadable">;
  /** How it is written when nothing is missing. */
  as?: (bytes: number) => string;
}

/** The size of items with everything inside, or the least that it can be. */
export function Size({ of, as }: Props) {
  const { t, bytes } = useText();
  if (of.unreadable === 0) return (as ?? bytes)(of.bytes);
  const missing = t("common.foldersNotCounted", { count: of.unreadable });
  return (
    <span aria-description={missing} {...tip(missing)}>
      {t("common.sizeAtLeast", { size: bytes(of.bytes) })}
    </span>
  );
}
