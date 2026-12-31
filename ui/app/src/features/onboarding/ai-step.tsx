import type { LocalModel } from "@goodfiles/contracts";
import { Cloud, Cpu, Info, Prohibit } from "@phosphor-icons/react";
import { useText } from "../../core/environment";
import css from "./ai-step.module.css";
import { type AiChoice, useOnboarding } from "./store";

/** What has to be downloaded, while that is known. */
function downloadSize(local: LocalModel | undefined): number | null {
  if (local?.state === "notInstalled") return local.downloadBytes;
  return local?.state === "downloading" ? local.totalBytes : null;
}

export function AiStep() {
  const { t, bytes } = useText();
  const { ai, aiStatus, aiError } = useOnboarding();
  const size = downloadSize(aiStatus?.local);
  const cards = [
    {
      value: "local",
      icon: Cpu,
      title: "aiLocalTitle",
      description:
        size === null
          ? t("onboarding.aiLocalDescriptionShort")
          : t("onboarding.aiLocalDescription", { size: bytes(size) }),
    },
    {
      value: "cloud",
      icon: Cloud,
      title: "aiCloudTitle",
      description: t("onboarding.aiCloudDescription"),
    },
    {
      value: "none",
      icon: Prohibit,
      title: "aiNoneTitle",
      description: t("onboarding.aiNoneDescription"),
    },
  ] satisfies { value: AiChoice; [key: string]: unknown }[];
  return (
    <>
      <div role="radiogroup" aria-labelledby="onboarding-title" className={css.cards}>
        {cards.map(({ value, icon: Glyph, title, description }) => {
          const disabled = value !== "none" && aiError !== null;
          return (
            <label key={value} className={css.card}>
              <input
                type="radio"
                name="onboarding-ai"
                className={css.input}
                checked={value === ai}
                aria-labelledby={`onboarding-${value}`}
                aria-describedby={`onboarding-${value}-note`}
                aria-disabled={disabled || undefined}
                onChange={() => !disabled && useOnboarding.setState({ ai: value })}
              />
              <Glyph className={css.icon} size={24} aria-hidden />
              <span id={`onboarding-${value}`} className={css.title}>
                {t(`onboarding.${title}`)}
              </span>
              <span id={`onboarding-${value}-note`} className={css.description}>
                {disabled ? t(`error.${aiError}`) : description}
              </span>
            </label>
          );
        })}
      </div>
      <p className={css.notice}>
        <Info size={16} aria-hidden />
        {t("onboarding.aiNotice")}
      </p>
    </>
  );
}
