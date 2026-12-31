import type { AiStatus } from "@goodfiles/contracts";
import { Button, ComboField, Dialog, IconButton, Select, Spinner, TextField } from "@goodfiles/kit";
import { CheckCircle, Eye, EyeSlash, WarningCircle } from "@phosphor-icons/react";
import { useRef, useState } from "react";
import { flushSync } from "react-dom";
import { call, HostError } from "../../core/bridge";
import { confirm } from "../../core/confirm";
import { useText } from "../../core/environment";
import { type Attempts, removeCloud, saveCloud } from "./cloud";
import {
  type CloudForm,
  type Failure,
  failureOfTest,
  formOf,
  keyHintOf,
  keyRuleOf,
  setupOf,
  suggestedBy,
} from "./cloud-form";
import { sameService } from "./consent";
import { useDialogs } from "./dialogs";
import css from "./dialogs.module.css";
import { useAi } from "./status";

const WIDTH = 500;
const FIELD_WIDTH = WIDTH - 2 * 28;

/** How the last test or attempt to save went. */
type Outcome = { state: "none" | "testing" | "passed" } | ({ state: "failed" } & Failure);

const none: Outcome = { state: "none" };
/** Never shown: the status is read before the dialog opens. */
const NOTHING: Pick<AiStatus, "cloud" | "providers"> = { cloud: null, providers: [] };
const codeOf = (error: unknown) => (error instanceof HostError ? error.info.code : "internal");

/** Sets up the cloud model. The key is only in this component, and only until it closes. */
export function CloudDialog() {
  const { t } = useText();
  const setup = useDialogs((state) => state.setup);
  const status = useAi((state) => state.status) ?? NOTHING;
  const [form, setForm] = useState<CloudForm | null>(null);
  const [visible, setVisible] = useState(false);
  const [outcome, setOutcome] = useState(none);
  /** Models that a service has named itself. */
  const [offered, setOffered] = useState<{ by: CloudForm; models: readonly string[] } | null>(null);
  const [saving, setSaving] = useState(false);
  /** The test whose result still counts. */
  const test = useRef(0);
  const attempts = useRef<Attempts>({ reset: false });

  if (setup && !form) setForm(formOf(status));

  const { providers, cloud } = status;
  const shown = form ?? formOf(status);
  const ready = setupOf(shown, status);
  const suggested = providers.find(({ id }) => id === shown.provider)?.models ?? [];
  const models = offered && sameService(offered.by, shown) ? offered.models : suggested;

  const change = (next: Partial<CloudForm>) => {
    test.current += 1;
    setOutcome(none);
    setForm({ ...shown, ...next });
    if (next.apiKey === "") setVisible(false);
  };
  const close = (saved: boolean) => {
    test.current += 1;
    // The dialog keeps what it shows while it fades out, which must not be the key.
    flushSync(() => {
      setForm({ ...shown, apiKey: "" });
      setVisible(false);
    });
    setup?.close(saved);
    setForm(null);
    setOutcome(none);
    setOffered(null);
    attempts.current = { reset: false };
  };

  const runTest = async () => {
    if (!ready || outcome.state === "testing") return;
    test.current += 1;
    const own = test.current;
    setOutcome({ state: "testing" });
    try {
      const { models: named } = await call("ai.testCloud", ready);
      if (own !== test.current) return;
      setOutcome({ state: "passed" });
      if (named.length > 0) setOffered({ by: { ...shown, apiKey: "" }, models: named });
    } catch (error) {
      if (own !== test.current) return;
      setOutcome({ state: "failed", ...failureOfTest(codeOf(error), shown, status) });
    }
  };
  const store = async (write: () => Promise<boolean>, saved: boolean) => {
    if (saving) return;
    test.current += 1;
    setSaving(true);
    const done = await write().catch(() => false);
    setSaving(false);
    if (done) close(saved);
    else setOutcome({ state: "failed", text: "ai.cloud.saveFailed" });
  };
  const remove = async () => {
    const sure = await confirm({
      title: "ai.removeCloud.title",
      description: "ai.removeCloud.description",
      confirm: "ai.removeCloud.confirm",
      danger: true,
    });
    if (sure) await store(() => removeCloud(attempts.current), false);
  };

  const missing = ready ? undefined : t("ai.unavailable.cloudIncomplete");
  return (
    <Dialog
      open={setup !== null && form !== null}
      width={WIDTH}
      title={t("ai.cloud.title")}
      onClose={() => !saving && close(false)}
      onSubmit={() => ready && void store(() => saveCloud(ready, attempts.current), true)}
      note={
        <span className={css.actions}>
          <Button
            size="large"
            disabled={!ready}
            reason={missing}
            onClick={() => !saving && void runTest()}
          >
            {t("ai.cloud.test")}
          </Button>
          {cloud && (
            <Button size="large" onClick={() => void remove()}>
              {t("ai.cloud.remove")}
            </Button>
          )}
        </span>
      }
      footer={
        <>
          <Button size="large" onClick={() => !saving && close(false)}>
            {t("common.cancel")}
          </Button>
          <Button
            type="submit"
            size="large"
            variant="primary"
            disabled={!ready}
            reason={missing}
            busy={saving}
          >
            {t("common.save")}
          </Button>
        </>
      }
    >
      <div className={css.fields}>
        <div>
          <span className={css.label} aria-hidden>
            {t("ai.cloud.provider")}
          </span>
          <Select
            label={t("ai.cloud.provider")}
            width={FIELD_WIDTH}
            value={shown.provider}
            options={providers.map(({ id, name }) => ({
              value: id,
              label: name || t("ai.cloud.providerOther"),
            }))}
            onChange={(id) => change(suggestedBy(id, status))}
          />
        </div>
        <TextField
          label={t("ai.cloud.endpoint")}
          inputMode="url"
          value={shown.baseUrl}
          onChange={(baseUrl) => change({ baseUrl })}
        />
        <TextField
          label={t("ai.cloud.apiKey")}
          type={visible ? "text" : "password"}
          value={shown.apiKey}
          onChange={(apiKey) => change({ apiKey })}
          placeholder={
            keyRuleOf(shown, status) === "stored" ? t("ai.cloud.apiKeySaved") : undefined
          }
          hint={<span className={css.hint}>{t(keyHintOf(shown, status))}</span>}
          end={
            shown.apiKey !== "" && (
              <IconButton
                icon={visible ? EyeSlash : Eye}
                label={t(visible ? "ai.cloud.apiKeyHide" : "ai.cloud.apiKeyShow")}
                onClick={() => setVisible(!visible)}
              />
            )
          }
        />
        <ComboField
          label={t("ai.cloud.model")}
          showLabel={t("ai.cloud.showModels")}
          options={models}
          value={shown.model}
          onChange={(model) => change({ model })}
          hint={<Outcome outcome={outcome} />}
        />
      </div>
    </Dialog>
  );
}

function Outcome({ outcome }: { outcome: Outcome }) {
  const { t } = useText();
  const { state } = outcome;
  const text = {
    none: () => t("ai.cloud.testHint"),
    testing: () => t("ai.cloud.testing"),
    passed: () => t("ai.cloud.testPassed"),
    failed: () => outcome.state === "failed" && t(outcome.text, outcome.values),
  }[state]();
  return (
    <span role="status" className={css.state} data-state={state}>
      {state === "testing" && <Spinner />}
      {state === "passed" && <CheckCircle size={14} weight="fill" aria-hidden />}
      {state === "failed" && <WarningCircle size={14} aria-hidden />}
      <span>{text}</span>
    </span>
  );
}
