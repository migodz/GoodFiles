import type { McpStatus } from "@goodfiles/contracts";
import { Button, Switch, TagLabel, tip } from "@goodfiles/kit";
import { Copy } from "@phosphor-icons/react";
import { useEffect, useState } from "react";
import { call } from "../../core/bridge";
import { useText } from "../../core/environment";
import { notify, showError } from "../../core/notice";
import { setSetting, useSetting } from "../../core/settings";
import { SettingRow, SettingsGroup, SettingsPage, useNote } from "../settings/rows";
import { TextButton } from "../settings/text-button";
import { Apps } from "./app-list";
import { tools } from "./entries";
import css from "./settings-page.module.css";
import { readMcpStatus, receive, useMcp } from "./status";

// Already while the page is being read, so that it seldom appears without its texts.
void readMcpStatus();

export default function McpSettings() {
  useEffect(() => void readMcpStatus(), []);
  return (
    <div className={css.page}>
      <SettingsPage row={63} gap={22}>
        <SettingsGroup closed>
          <Enable />
        </SettingsGroup>
        <Command />
        <Apps />
        <Tools />
      </SettingsPage>
    </div>
  );
}

function Enable() {
  const { t } = useText();
  const name = "mcp.enable";
  const control = `${name}.switch`;
  const enabled = useSetting<boolean>("mcp.enabled");
  const failed = useMcp(({ status }) => Boolean(status?.enabled && status.error));
  const problem = enabled && failed;
  return (
    <SettingRow
      name={name}
      control={control}
      height={61}
      {...(problem && { note: <Problem />, tone: "danger" })}
    >
      <Switch
        id={control}
        label={t(`${name}.title`)}
        checked={enabled}
        onChange={(on) => void setSetting("mcp.enabled", on)}
        {...useNote(name)}
      />
    </SettingRow>
  );
}

function Problem() {
  const { t } = useText();
  const [busy, setBusy] = useState(false);
  const restart = async () => {
    setBusy(true);
    try {
      receive(await call("mcp.restart"));
    } catch (error) {
      showError(error);
    }
    setBusy(false);
  };
  return (
    <span className={css.problem}>
      <span role="alert">{t("mcp.failed")}</span>
      <TextButton busy={busy} onClick={() => void restart()}>
        {t("mcp.retry")}
      </TextButton>
    </span>
  );
}

const commandOf = (status: McpStatus | null) => status?.connectCommand ?? "";

function Command() {
  const { t } = useText();
  const enabled = useSetting<boolean>("mcp.enabled");
  const command = useMcp(({ status }) => commandOf(status));
  const unavailable = useMcp((state) => state.unavailable);
  const copy = async () => {
    try {
      await call("shell.setClipboardText", { text: command });
      notify({ kind: "info", icon: Copy, text: "mcp.commandCopied" });
    } catch (error) {
      showError(error);
    }
  };
  const reason = unavailable || (!enabled && "mcp.unavailable.off");
  return (
    <SettingsGroup title="mcp.sectionCommand">
      <div className={css.command} data-disabled={!enabled || undefined}>
        <span id="mcp.command" className={css.code} {...tip(command, { cut: true })}>
          {command}
        </span>
        <span className={css.copy}>
          <Button
            disabled={Boolean(reason)}
            reason={reason ? t(reason) : undefined}
            describedBy={reason ? undefined : "mcp.command"}
            onClick={() => void copy()}
          >
            <Copy size={15} aria-hidden />
            {t("mcp.copy")}
          </Button>
        </span>
      </div>
      {unavailable && (
        <p className={css.unavailable}>
          {t(unavailable)}
          <TextButton onClick={() => void readMcpStatus()}>{t("mcp.retry")}</TextButton>
        </p>
      )}
    </SettingsGroup>
  );
}

function Tools() {
  const { t } = useText();
  return (
    <SettingsGroup title="mcp.sectionTools" description="mcp.toolsDescription">
      <ul className={css.tools}>
        {tools.map(({ name, text, changes }) => (
          <li key={name} className={css.tool}>
            <span className={css.name}>{name}</span>
            <span className={css.text} {...tip(t(text), { cut: true })}>
              {t(text)}
            </span>
            <TagLabel color={changes ? "amber" : "green"}>
              {t(changes ? "mcp.toolAsks" : "mcp.toolRead")}
            </TagLabel>
          </li>
        ))}
      </ul>
    </SettingsGroup>
  );
}
