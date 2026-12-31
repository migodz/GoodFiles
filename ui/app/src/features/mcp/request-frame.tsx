import type { McpApproval } from "@goodfiles/contracts";
import { Button, Dialog, keysText, tip } from "@goodfiles/kit";
import { type ReactNode, useEffect, useReducer } from "react";
import { useText } from "../../core/environment";
import { now } from "../../core/params";
import { PathLine } from "./path-line";
import { remaining } from "./remaining";
import css from "./request-frame.module.css";
import { postpone } from "./requests";
import { titleOf } from "./texts";

interface Props {
  approval: McpApproval;
  open: boolean;
  width: number;
  /** The answer that is on its way. */
  sending: "deny" | "allow" | null;
  onDeny: () => void;
  /** The main button. Only a press on it allows anything: Enter elsewhere does not. */
  allow: ReactNode;
  children: ReactNode;
}

const ABOUT = "mcp.request.about";
const PROGRAM = "mcp.request.program";

/** What the dialogs for all requests have in common. Only the part in the middle scrolls. */
export function RequestFrame(props: Props) {
  const { approval, open, width, sending, onDeny, allow, children } = props;
  const { client, plan, expiresMs, id } = approval;
  const { t } = useText();
  const { text, count = 0 } = titleOf(approval);
  return (
    <Dialog
      bare
      open={open}
      title={t(text, { app: client.name, count })}
      describedBy={`${ABOUT} ${PROGRAM}`}
      width={width}
      onClose={() => postpone(id)}
      note={<Remaining until={expiresMs} />}
      footer={
        <>
          <Button
            size="large"
            busy={sending === "deny"}
            disabled={sending === "allow"}
            onClick={onDeny}
          >
            {t("mcp.requestDeny")}
          </Button>
          {allow}
        </>
      }
    >
      <header className={css.header}>
        <Title text={text} app={client.name} count={count} />
        <p id={ABOUT} className={css.description}>
          {plan
            ? t("mcp.requestDescription", { shortcut: keysText("Ctrl+Z") })
            : t("mcp.requestConnectDescription")}
        </p>
        {plan && (
          <div className={css.program}>
            <Program program={client.program} text={(path) => t("mcp.requestSource", { path })} />
          </div>
        )}
      </header>
      {children}
    </Dialog>
  );
}

/** Stands in for the name. No text has it: it is from the private use area. */
const NAME = "\uE001";

/** One line, in which only the name is cut: what is asked for must be there. */
function Title({ text, app, count }: { text: string; app: string; count: number }) {
  const { t } = useText();
  const [before, after] = t(text, { app: NAME, count }).split(NAME);
  const whole = t(text, { app, count });
  return (
    <h2 className={css.title} aria-label={whole} {...tip(whole, { cut: true })}>
      <span>{before}</span>
      <bdi className={css.app}>{app}</bdi>
      <span>{after}</span>
    </h2>
  );
}

function Remaining({ until }: { until: number }) {
  const { t } = useText();
  const [, look] = useReducer((looks: number) => looks + 1, 0);
  const { text, count, again } = remaining(until - now().getTime());
  useEffect(() => {
    if (again === null) return;
    const timer = setTimeout(look, again);
    return () => clearTimeout(timer);
  });
  const says = t(text, { count });
  return (
    <span className={css.remaining} {...tip(says, { cut: true })}>
      {says}
    </span>
  );
}

/** Where the request comes from. Unlike the name, the application cannot choose it. */
export function Program(props: { program: string | null; text?: (path: string) => string }) {
  const { program, text } = props;
  const { t } = useText();
  return program === null ? (
    <span id={PROGRAM}>{t("mcp.unknownProgram")}</span>
  ) : (
    <PathLine id={PROGRAM} path={program} {...(text && { text })} />
  );
}
