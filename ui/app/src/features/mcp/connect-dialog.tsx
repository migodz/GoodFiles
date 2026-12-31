import type { McpAccess, McpApproval } from "@goodfiles/contracts";
import { Button, ScrollArea, Segmented, tip } from "@goodfiles/kit";
import { AppWindow, Code } from "@phosphor-icons/react";
import { useRef, useState } from "react";
import { useText } from "../../core/environment";
import css from "./connect-dialog.module.css";
import { useDraft } from "./drafts";
import { FolderList } from "./folder-list";
import { Program, RequestFrame } from "./request-frame";
import { answer } from "./requests";

type Offered = Exclude<McpAccess, "disabled">;

const accesses: Record<Offered, { name: string; means: string }> = {
  readOnly: { name: "mcp.permission.readOnly", means: "mcp.accessReadOnly" },
  readAndOrganise: { name: "mcp.permission.organize", means: "mcp.accessOrganize" },
};
const MEANS = "mcp.request.access";

/** An application asks to connect. The user chooses what it may do, and where. */
export function ConnectDialog({ approval, open }: { approval: McpApproval; open: boolean }) {
  const { t } = useText();
  const { id, client } = approval;
  const scroller = useRef<HTMLDivElement>(null);
  const [{ access, folders }, setDraft] = useDraft(id, () => ({
    access: (client.access === "readAndOrganise" ? client.access : "readOnly") as Offered,
    folders: [] as readonly string[],
  }));
  const [refused, setRefused] = useState(false);
  const [sending, setSending] = useState<"deny" | "allow" | null>(null);
  const send = async (kind: "deny" | "allow") => {
    if (sending) return;
    setSending(kind);
    const error = await answer(
      id,
      kind === "deny" ? { kind: "decline" } : { kind: "connect", access, folders: [...folders] },
    );
    setRefused(error !== null);
    setSending(null);
  };
  const Glyph = client.kind === "codeEditor" ? Code : AppWindow;
  const none = folders.length === 0;
  return (
    <RequestFrame
      approval={approval}
      open={open}
      width={500}
      sending={sending}
      onDeny={() => void send("deny")}
      allow={
        <Button
          size="large"
          variant="primary"
          busy={sending === "allow"}
          disabled={none || sending === "deny"}
          reason={none ? t("mcp.unavailable.noFolder") : undefined}
          onClick={() => void send("allow")}
        >
          {t("mcp.requestAllow")}
        </Button>
      }
    >
      <ScrollArea scroller={scroller} className={css.body}>
        <div className={css.app}>
          <span className={css.icon} aria-hidden="true">
            <Glyph size={19} />
          </span>
          <div className={css.about}>
            <bdi className={css.name} {...tip(client.name, { cut: true })}>
              {client.name}
            </bdi>
            <div className={css.program}>
              <Program program={client.program} />
            </div>
          </div>
        </div>
        <div className={css.field}>
          <span className={css.label}>{t("mcp.access")}</span>
          <div className={css.access}>
            <Segmented
              wide
              label={t("mcp.access")}
              describedBy={MEANS}
              value={access}
              onChange={(chosen) => setDraft((draft) => ({ ...draft, access: chosen }))}
              options={Object.entries(accesses).map(([value, { name }]) => ({
                value: value as Offered,
                label: t(name),
              }))}
            />
          </div>
          <p id={MEANS} className={css.means}>
            {t(accesses[access].means)}
          </p>
        </div>
        <div className={css.field} role="group" aria-label={t("mcp.folders")}>
          <span className={css.label}>{t("mcp.folders")}</span>
          <FolderList
            folders={folders}
            onChange={(change) =>
              setDraft((draft) => ({ ...draft, folders: change(draft.folders) }))
            }
            refused={refused}
            onRefused={setRefused}
          />
        </div>
      </ScrollArea>
    </RequestFrame>
  );
}
