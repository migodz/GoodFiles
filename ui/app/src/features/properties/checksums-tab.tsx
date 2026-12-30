import { Banner, Button, IconButton, ProgressBar, TextField } from "@goodfiles/kit";
import { CheckCircle, Copy, WarningCircle } from "@phosphor-icons/react";
import { useState } from "react";
import { call } from "../../core/bridge";
import { useText } from "../../core/environment";
import {
  ALGORITHMS,
  calculate,
  stopChecksums,
  useChecksumProgress,
  useChecksums,
} from "./checksums";
import css from "./checksums-tab.module.css";
import { compare } from "./model";
import { Row } from "./rows";
import type { Subject } from "./store";

interface Props {
  subject: Subject;
  onError: (error: unknown) => void;
}

export function ChecksumsTab({ subject, onError }: Props) {
  const { t } = useText();
  const { values, running, error } = useChecksums();
  const progress = useChecksumProgress();
  const [pasted, setPasted] = useState("");
  const [item] = subject.items;
  const same = compare(pasted, Object.values(values));
  // The one it belongs to can still be on its way.
  const result = same === false && running ? null : same;
  const percent = `${Math.floor((progress ?? 0) * 100)}%`;
  const copy = (text: string) => call("shell.setClipboardText", { text }).catch(onError);
  return (
    <>
      {ALGORITHMS.map(({ id, label }) => {
        const value = values[id];
        return (
          <Row
            key={id}
            label={label}
            action={
              value && (
                <IconButton
                  icon={Copy}
                  size={16}
                  label={t("properties.copyChecksum", { algorithm: label })}
                  onClick={() => void copy(value)}
                />
              )
            }
          >
            <span className={css.value} title={value}>
              {value ?? ""}
            </span>
          </Row>
        );
      })}
      <div className={css.action}>
        {running ? (
          <>
            <Button onClick={stopChecksums}>{t("properties.stop")}</Button>
            <div className={css.progress}>
              <span>{t("properties.checksumCalculating", { percent })}</span>
              <ProgressBar value={progress} label={t("properties.checksumCalculate")} />
            </div>
          </>
        ) : (
          <Button onClick={() => item && void calculate(item)}>
            {t("properties.checksumCalculate")}
          </Button>
        )}
      </div>
      {error && error.info.code !== "cancelled" && (
        <Banner
          icon={WarningCircle}
          tone="danger"
          inside
          alert
          title={t(`error.${error.info.code}`)}
        />
      )}
      <TextField
        hideLabel
        label={t("properties.checksumCompare")}
        placeholder={t("properties.checksumCompare")}
        value={pasted}
        clearLabel={t("properties.clear")}
        onChange={setPasted}
      />
      <p className={css.result} role="status" data-same={result ?? undefined}>
        {result === true && <CheckCircle size={16} aria-hidden />}
        {result === false && <WarningCircle size={16} aria-hidden />}
        {result !== null && t(`properties.checksum${result ? "Match" : "Mismatch"}`)}
      </p>
    </>
  );
}
