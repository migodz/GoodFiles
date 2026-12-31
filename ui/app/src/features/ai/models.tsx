import type { LocalModel, ModelPlace } from "@goodfiles/contracts";
import { ProgressBar, tip } from "@goodfiles/kit";
import { Circle, Cloud, Cpu, type Icon, RadioButton } from "@phosphor-icons/react";
import { type ReactNode, useEffect, useState } from "react";
import { call } from "../../core/bridge";
import { confirm } from "../../core/confirm";
import { useText } from "../../core/environment";
import { showError } from "../../core/notice";
import { useSetting } from "../../core/settings";
import { SettingsGroup } from "../settings/rows";
import { useSuccessor } from "../settings/successor";
import { TextButton } from "../settings/text-button";
import { openCloudSetup } from "./dialogs";
import { chooseModel, failureOf, localText } from "./model";
import css from "./models.module.css";
import { serviceName } from "./service";
import { readAiStatus, useAi } from "./status";

export function Models() {
  const { t } = useText();
  return (
    <SettingsGroup title="ai.sectionModel">
      <div className={css.models}>
        <div role="radiogroup" aria-label={t("ai.sectionModel")} className={css.cards}>
          <Card place="local" icon={Cpu} status={<LocalStatus />} actions={<LocalActions />}>
            <Progress />
          </Card>
          <Card place="cloud" icon={Cloud} status={<CloudStatus />} actions={<CloudActions />} />
        </div>
        <Problem />
      </div>
      <Spoken />
    </SettingsGroup>
  );
}

interface CardProps {
  place: ModelPlace;
  icon: Icon;
  /** How it stands, for its last line. */
  status: ReactNode;
  actions: ReactNode;
  children?: ReactNode;
}

/** Can be pressed anywhere. Its actions are stops of their own and do not choose it. */
function Card({ place, icon: Glyph, status, actions, children }: CardProps) {
  const { t } = useText();
  const enabled = useSetting<boolean>("ai.enabled");
  const chosen = useSetting<string>("ai.model") === place;
  const name = `ai.${place}`;
  const reason = enabled ? undefined : t("ai.unavailable.off");
  const Mark = chosen ? RadioButton : Circle;
  return (
    <div
      className={css.card}
      data-chosen={chosen || undefined}
      data-disabled={!enabled || undefined}
    >
      <input
        type="radio"
        name="ai.model"
        className={css.input}
        checked={chosen}
        onChange={() => enabled && void chooseModel(place).catch(showError)}
        aria-labelledby={`${name}.name`}
        aria-describedby={enabled ? `${name}.note ${name}.status` : undefined}
        aria-disabled={!enabled || undefined}
        aria-description={reason}
        {...tip(reason)}
      />
      <span className={css.head}>
        <Glyph size={20} aria-hidden />
        <span id={`${name}.name`} className={css.name}>
          {t(`${name}.title`)}
        </span>
        <Mark className={css.mark} size={20} weight={chosen ? "fill" : "regular"} aria-hidden />
      </span>
      <span id={`${name}.note`} className={css.note}>
        {t(`${name}.description`)}
      </span>
      <span className={css.line}>
        <span id={`${name}.status`} className={css.status}>
          {status}
        </span>
        {actions}
      </span>
      {children}
    </div>
  );
}

const useLocal = (): LocalModel | undefined => useAi(({ status }) => status?.local);
const useLocalState = () => useAi(({ status }) => status?.local.state);

/** The only parts that are drawn again while a download goes on are this and the next one. */
function LocalStatus() {
  const text = useText();
  const local = useLocal();
  return (
    <span className={css.text} data-failed={local?.state === "failed" || undefined}>
      {local && localText(local, text)}
    </span>
  );
}

function Progress() {
  const { t } = useText();
  const local = useLocal();
  if (local?.state !== "downloading") return null;
  const { doneBytes, totalBytes } = local;
  return (
    <span className={css.progress}>
      <span>
        <ProgressBar
          value={totalBytes > 0 ? doneBytes / totalBytes : null}
          label={t("ai.local.title")}
        />
      </span>
    </span>
  );
}

async function removeModel(size: string): Promise<void> {
  const sure = await confirm({
    title: "ai.deleteModel.title",
    description: "ai.deleteModel.description",
    values: { size },
    confirm: "ai.deleteModel.confirm",
    danger: true,
  });
  if (sure) await call("ai.removeLocal");
}

type ActionName = "download" | "update" | "retry" | "resume" | "pause" | "cancel" | "delete";

/** In the order in which they stand. */
const actions: Record<LocalModel["state"], readonly ActionName[]> = {
  notInstalled: ["download"],
  downloading: ["pause", "cancel"],
  paused: ["resume", "cancel"],
  verifying: [],
  installed: ["delete"],
  outdated: ["update", "delete"],
  failed: ["retry", "cancel"],
};

function LocalActions() {
  const { t, bytes } = useText();
  const state = useLocalState();
  const enabled = useSetting<boolean>("ai.enabled");
  const [busy, setBusy] = useState(false);
  const kept = useSuccessor<HTMLSpanElement>(
    (box) => box.querySelector("button") ?? box.closest(`.${css.card}`)?.querySelector("input"),
  );
  if (!state) return null;

  const run = async (action: ActionName) => {
    const local = useAi.getState().status?.local;
    setBusy(true);
    try {
      if (action === "pause") await call("ai.pauseLocal");
      else if (action === "cancel") await call("ai.cancelLocal");
      else if (action !== "delete") await call("ai.installLocal");
      else if (local && "bytes" in local) await removeModel(bytes(local.bytes));
    } catch (error) {
      showError(error);
    }
    setBusy(false);
  };
  return (
    <span className={css.actions} {...kept}>
      {actions[state].map((action, place) => (
        <TextButton
          // The keyboard stays where it is while "pause" becomes "resume".
          // biome-ignore lint/suspicious/noArrayIndexKey: see above
          key={place}
          busy={busy}
          reason={enabled || action === "delete" ? undefined : t("ai.unavailable.off")}
          describedBy="ai.local.name"
          onClick={() => void run(action)}
        >
          {t(`ai.local.${action}`)}
        </TextButton>
      ))}
    </span>
  );
}

function CloudStatus() {
  const { t } = useText();
  const status = useAi((state) => state.status);
  if (!status) return null;
  const { cloud, providers } = status;
  if (!cloud) return t("ai.cloud.notConfigured");
  return t("ai.cloud.configured", { provider: serviceName(cloud, providers) });
}

function CloudActions() {
  const { t } = useText();
  const known = useAi(({ status }) => status !== null);
  const enabled = useSetting<boolean>("ai.enabled");
  if (!known) return null;
  return (
    <span className={css.actions}>
      <TextButton
        reason={enabled ? undefined : t("ai.unavailable.off")}
        describedBy="ai.cloud.name"
        onClick={() => void openCloudSetup().catch(showError)}
      >
        {t("ai.cloud.setUp")}
      </TextButton>
    </span>
  );
}

/** Why the last download has ended early, or why nothing is known about the models. */
function Problem() {
  const { t } = useText();
  const unavailable = useAi((state) => state.unavailable);
  const failure = useAi(({ status }) => failureOf(status?.local));
  if (unavailable) {
    return (
      <p className={css.problem}>
        {t(unavailable)}
        <TextButton onClick={() => void readAiStatus()}>{t("ai.local.retry")}</TextButton>
      </p>
    );
  }
  return failure && <p className={css.problem}>{t(failure)}</p>;
}

/** Says when a download starts, stops or ends, but not how far it is. */
function Spoken() {
  const text = useText();
  const [spoken, setSpoken] = useState("");
  useEffect(
    () =>
      useAi.subscribe(({ status: now }, { status: before }) => {
        if (!now || !before || now.local.state === before.local.state) return;
        const failure = failureOf(now.local);
        setSpoken(failure ? text.t(failure) : localText(now.local, text));
      }),
    [text],
  );
  return (
    <span role="status" className={css.spoken}>
      {spoken}
    </span>
  );
}
