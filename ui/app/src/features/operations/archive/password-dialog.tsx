import { Button } from "@goodfiles/kit";
import { useEffect, useRef, useState } from "react";
import { useText } from "../../../core/environment";
import { showError } from "../../../core/notice";
import type { Asking } from "../ask";
import { shortName } from "../confirm-dialog";
import { Dialog } from "../dialog";
import css from "./archive.module.css";
import { PasswordField } from "./password-field";

interface Props {
  asking: Asking;
  name: string;
  /** One was tried before and turned out to be wrong only later. */
  wrong: boolean;
  /** Resolves to whether it is the right one. */
  check: (password: string) => Promise<boolean>;
  /** Closed without a password, perhaps while one was being checked. */
  onCancel: () => void;
}

export function PasswordDialog({ asking, name, wrong: before, check, onCancel }: Props) {
  const { t } = useText();
  const { open, answer } = asking;
  const [password, setPassword] = useState("");
  const [wrong, setWrong] = useState(before);
  const [checking, setChecking] = useState(false);
  const field = useRef<HTMLInputElement>(null);
  useEffect(() => {
    if (wrong && !checking) field.current?.select();
  }, [wrong, checking]);
  const submit = async () => {
    if (password === "" || checking) return;
    setChecking(true);
    try {
      if (await check(password)) answer(true);
      else setWrong(true);
    } catch (error) {
      showError(error);
    } finally {
      setChecking(false);
    }
  };
  const cancel = () => {
    onCancel();
    answer(false);
  };
  return (
    <Dialog
      open={open}
      title={t("operations.archive.passwordTitle", { name: shortName(name) })}
      description={t("operations.archive.passwordHint")}
      width={480}
      onClose={cancel}
      onSubmit={() => void submit()}
      actions={
        <>
          <Button size="large" onClick={cancel}>
            {t("operations.cancel")}
          </Button>
          <Button
            size="large"
            variant="primary"
            type="submit"
            busy={checking}
            disabled={password === ""}
          >
            {t("operations.archive.passwordConfirm")}
          </Button>
        </>
      }
    >
      <div className={css.form}>
        <PasswordField
          ref={field}
          value={password}
          readOnly={checking}
          onChange={(value) => {
            setPassword(value);
            setWrong(false);
          }}
          error={wrong && !checking ? t("operations.archive.passwordWrong") : undefined}
        />
      </div>
    </Dialog>
  );
}
