import type { McpApproval, ProposedChange } from "@goodfiles/contracts";
import { Button } from "@goodfiles/kit";
import { useMemo, useState } from "react";
import { useText } from "../../core/environment";
import { ChangeList } from "./change-list";
import { type Chosen, reviewOf } from "./changes";
import { useDraft } from "./drafts";
import { RequestFrame } from "./request-frame";
import { answer } from "./requests";

interface Props {
  approval: McpApproval;
  changes: readonly ProposedChange[];
  open: boolean;
}

/** An application asks for changes. The user sees all of them and chooses which are made. */
export function ChangesDialog({ approval, changes, open }: Props) {
  const { t } = useText();
  const { id } = approval;
  const review = useMemo(() => reviewOf(changes), [changes]);
  const [chosen, setChosen] = useDraft<Chosen>(id, () => review.all);
  const [sending, setSending] = useState<"deny" | "allow" | null>(null);
  const send = async (kind: "deny" | "allow") => {
    if (sending) return;
    setSending(kind);
    await answer(
      id,
      kind === "deny" ? { kind: "decline" } : { kind: "apply", changes: review.accepted(chosen) },
    );
    setSending(null);
  };
  return (
    <RequestFrame
      approval={approval}
      open={open}
      width={560}
      sending={sending}
      onDeny={() => void send("deny")}
      allow={
        <Button
          size="large"
          variant="primary"
          busy={sending === "allow"}
          disabled={chosen.size === 0 || sending === "deny"}
          onClick={() => void send("allow")}
        >
          {t("mcp.requestAllowCount", { count: chosen.size })}
        </Button>
      }
    >
      {/* What was sent stays on screen as it was. */}
      <ChangeList review={review} chosen={chosen} onChange={sending ? undefined : setChosen} />
    </RequestFrame>
  );
}
