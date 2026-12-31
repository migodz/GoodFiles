import type { CompressionLevel, ItemRef } from "@goodfiles/contracts";
import { Button, Checkbox, Segmented, Select, TextField } from "@goodfiles/kit";
import { useEffect, useRef, useState } from "react";
import { useText } from "../../../core/environment";
import type { Asking } from "../ask";
import { Dialog } from "../dialog";
import { useNameReason } from "../name-reason";
import { nameProblem } from "../names";
import { PlaceField } from "../place-field";
import { shortName } from "../short-name";
import { Size } from "../size";
import { useTotal } from "../total";
import css from "./archive.module.css";
import { PasswordField } from "./password-field";

const FORMATS = [
  { value: "zip", label: "ZIP" },
  { value: "7z", label: "7z" },
  { value: "tar", label: "TAR" },
] as const;
const LEVELS: readonly CompressionLevel[] = ["fast", "normal", "best", "store"];

export interface Wanted {
  archive: string;
  level: CompressionLevel;
  password: string | null;
}

interface Props {
  asking: Asking;
  items: readonly ItemRef[];
  /** Of the only item. */
  only: string | undefined;
  /** What the archive may be called, and where the items are. */
  name: string;
  folder: string;
  onConfirm: (wanted: Wanted) => void;
}

export function CompressDialog(props: Props) {
  const { asking, items, only, name: proposed, folder: from, onConfirm } = props;
  const { open, answer } = asking;
  const { t, bytes } = useText();
  const reason = useNameReason();
  const [name, setName] = useState(proposed);
  const [format, setFormat] = useState<(typeof FORMATS)[number]["value"]>("zip");
  const [chosen, setLevel] = useState<CompressionLevel>("normal");
  const [folder, setFolder] = useState(from);
  const [locked, setLocked] = useState(false);
  const [password, setPassword] = useState("");
  const total = useTotal(open ? items : null);
  const nameField = useRef<HTMLInputElement>(null);
  const passwordField = useRef<HTMLInputElement>(null);
  useEffect(() => nameField.current?.select(), []);

  // It only puts files together: they are neither made smaller nor protected.
  const plain = format === "tar";
  const encrypts = locked && !plain;
  useEffect(() => {
    if (encrypts) passwordField.current?.focus();
  }, [encrypts]);
  const stem = name.trim();
  const problem = stem === "" ? "empty" : nameProblem(`${stem}.${format}`);
  const isReady = !problem && !(encrypts && password === "");
  const confirm = () => {
    if (!isReady) return;
    onConfirm({
      archive: `${folder.replace(/\\$/, "")}\\${stem}.${format}`,
      level: plain ? "store" : chosen,
      password: encrypts ? password : null,
    });
    answer(true);
  };
  const levels = LEVELS.map((value) => ({
    value,
    label: t(`operations.archive.level.${value}`),
    disabled: plain && value !== "store",
  }));
  return (
    <Dialog
      open={open}
      title={
        only
          ? t("operations.archive.compressOne", { name: shortName(only) })
          : t("operations.archive.compressCount", { count: items.length })
      }
      width={480}
      onClose={() => answer(false)}
      onSubmit={confirm}
      note={
        total && (
          <span className={css.size}>
            <Size
              of={total}
              as={(size) => t("operations.archive.originalSize", { size: bytes(size) })}
            />
          </span>
        )
      }
      footer={
        <>
          <Button size="large" onClick={() => answer(false)}>
            {t("operations.cancel")}
          </Button>
          <Button size="large" variant="primary" type="submit" disabled={!isReady}>
            {t("operations.archive.compressStart")}
          </Button>
        </>
      }
    >
      <div className={css.form}>
        <div className={css.name}>
          <TextField
            ref={nameField}
            label={t("operations.archive.fileName")}
            value={name}
            onChange={setName}
            error={problem ? reason(problem, stem) : undefined}
          />
          <div className={css.format}>
            <Select
              label={t("operations.archive.format")}
              options={FORMATS}
              value={format}
              onChange={setFormat}
            />
          </div>
        </div>
        <div>
          <span className={css.label}>{t("operations.archive.level")}</span>
          <Segmented
            wide
            label={t("operations.archive.level")}
            options={levels}
            value={plain ? "store" : chosen}
            onChange={setLevel}
          />
        </div>
        <PlaceField
          label={t("operations.archive.saveTo")}
          path={folder}
          from={from}
          onChange={setFolder}
        />
        <div className={css.locked}>
          <Checkbox checked={encrypts} disabled={plain} onChange={setLocked}>
            {t("operations.archive.encrypt")}
          </Checkbox>
          {encrypts && (
            <PasswordField hideLabel ref={passwordField} value={password} onChange={setPassword} />
          )}
        </div>
      </div>
    </Dialog>
  );
}
