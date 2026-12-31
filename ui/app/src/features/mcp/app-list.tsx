import type { McpAccess, McpClient } from "@goodfiles/contracts";
import { IconButton, MenuButton, type MenuEntry, Select, tip } from "@goodfiles/kit";
import { AppWindow, Code, DotsThree, Plugs } from "@phosphor-icons/react";
import { useEffect, useLayoutEffect, useMemo, useRef, useState } from "react";
import { call } from "../../core/bridge";
import { confirm } from "../../core/confirm";
import { useText } from "../../core/environment";
import { notify, showError } from "../../core/notice";
import { useSetting } from "../../core/settings";
import { foldPath } from "../settings/paths";
import { SettingsGroup } from "../settings/rows";
import { useSuccessor } from "../settings/successor";
import css from "./app-list.module.css";
import { appText, moreAbout, sameNames } from "./apps";
import { APPS } from "./entries";
import { chooseFolders } from "./folder-access";
import { receive, updateClient, useMcp } from "./status";

/** "5 minutes ago" becomes six while it is on screen. */
const AGAIN_MS = 20_000;

export function Apps() {
  const { t } = useText();
  const clients = useMcp(({ status }) => status?.clients);
  const same = useMemo(() => sameNames(clients ?? []), [clients]);
  const [, setTicks] = useState(0);
  useEffect(() => {
    const timer = setInterval(() => setTicks((ticks) => ticks + 1), AGAIN_MS);
    return () => clearInterval(timer);
  }, []);

  const kept = useSuccessor<HTMLDivElement>((list, place) => {
    const row = list.children[Math.min(place, list.children.length - 1)];
    return row?.querySelector<HTMLElement>("button[aria-haspopup='menu']") ?? empty.current;
  });
  const empty = useRef<HTMLParagraphElement>(null);
  if (!clients) return null;
  return (
    <SettingsGroup title="mcp.sectionApps" id={APPS}>
      <div {...kept}>
        {clients.map((client) => (
          <App key={client.id} client={client} sameName={same.has(client.id)} />
        ))}
        {clients.length === 0 && (
          <p ref={empty} className={css.empty} tabIndex={-1}>
            {t("mcp.appsEmpty")}
          </p>
        )}
      </div>
    </SettingsGroup>
  );
}

const accesses: readonly [McpAccess, message: string][] = [
  ["readAndOrganise", "mcp.permission.organize"],
  ["readOnly", "mcp.permission.readOnly"],
  ["disabled", "mcp.permission.none"],
];

async function disconnect({ id, name }: McpClient): Promise<void> {
  const values = { app: name };
  const sure = await confirm({
    title: "mcp.disconnectApp.title",
    description: "mcp.disconnectApp.description",
    values,
    confirm: "mcp.disconnectApp.confirm",
  });
  if (!sure) return;
  receive(await call("mcp.removeClient", { id }));
  notify({ kind: "info", icon: Plugs, text: "mcp.disconnected", values });
}

function App({ client: stored, sameName }: { client: McpClient; sameName: boolean }) {
  const { t } = useText();
  const { id, name, kind } = stored;
  const changing = useMcp((state) => state.changing[id]);
  const client = changing ? { ...stored, ...changing } : stored;
  const enabled = useSetting<boolean>("mcp.enabled");
  const Glyph = kind === "codeEditor" ? Code : AppWindow;
  const text = `mcp.app.${id}`;

  const changeFolders = async (access?: McpAccess) => {
    const folders = await chooseFolders?.(client);
    if (folders) await updateClient(id, { folders, ...(access && { access }) });
  };
  const allow = (access: McpAccess) => {
    if (access === "disabled" || client.folders.length > 0) void updateClient(id, { access });
    else changeFolders(access).catch(showError);
  };
  const noFolder = !chooseFolders && client.folders.length === 0;
  const options = accesses.map(([value, message]) => ({
    value,
    label: t(message),
    ...(noFolder &&
      value !== "disabled" && { disabled: true, reason: t("mcp.unavailable.noFolder") }),
  }));
  const entries: MenuEntry[] = [
    ...(chooseFolders
      ? [
          {
            id: "folders",
            label: t("mcp.changeFolders"),
            onSelect: () => void changeFolders().catch(showError),
          },
          "divider" as const,
        ]
      : []),
    {
      id: "disconnect",
      label: t("mcp.disconnect"),
      onSelect: () => void disconnect(client).catch(showError),
    },
  ];
  return (
    <div className={css.app} data-off={client.access === "disabled" || undefined}>
      <span className={css.icon} aria-hidden="true">
        <Glyph size={19} />
      </span>
      <div className={css.text}>
        <span id={`${text}.name`} className={css.name} {...tip(name, { cut: true })}>
          {name}
        </span>
        <Status id={`${text}.status`} client={client} sameName={sameName} />
      </div>
      <div className={css.controls}>
        <div className={css.select}>
          <Select
            label={name}
            options={options}
            value={client.access}
            onChange={allow}
            disabled={!enabled}
            reason={enabled ? undefined : t("mcp.unavailable.off")}
            describedBy={enabled ? `${text}.status` : undefined}
          />
        </div>
        <MenuButton label={t("mcp.moreActions")} entries={entries}>
          {(trigger) => (
            <IconButton
              icon={DotsThree}
              size={18}
              label={t("mcp.moreActions")}
              describedBy={`${text}.name ${text}.status`}
              {...trigger}
            />
          )}
        </MenuButton>
      </div>
    </div>
  );
}

interface StatusProps {
  id: string;
  client: McpClient;
  sameName: boolean;
}

/** One line. Where a path does not fit, its middle is left out, and the tooltip has all of it. */
function Status({ id, client, sameName }: StatusProps) {
  const text = useText();
  const whole = appText(client, text);
  const more = moreAbout(client, sameName);
  const box = useRef<HTMLSpanElement>(null);
  const measured = useRef<HTMLSpanElement>(null);
  const [folded, setFolded] = useState(false);
  // biome-ignore lint/correctness/useExhaustiveDependencies: another text has another width
  useLayoutEffect(() => {
    const measure = () => {
      if (box.current && measured.current) {
        setFolded(measured.current.offsetWidth > box.current.clientWidth);
      }
    };
    measure();
    const observer = new ResizeObserver(measure);
    if (box.current) observer.observe(box.current);
    return () => observer.disconnect();
  }, [whole]);
  const [only] = client.folders;
  return (
    <span
      ref={box}
      className={css.status}
      {...tip(folded ? [whole, ...more].join("\n") : more.join("\n"))}
    >
      <span id={id} hidden>
        {[whole, ...more].join("\n")}
      </span>
      <span ref={measured} className={css.measured} aria-hidden="true">
        {whole}
      </span>
      <span>{folded && only !== undefined ? appText(client, text, foldPath(only)) : whole}</span>
    </span>
  );
}
