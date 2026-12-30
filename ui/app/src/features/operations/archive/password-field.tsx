import { IconButton, TextField } from "@goodfiles/kit";
import { Eye, EyeSlash } from "@phosphor-icons/react";
import { type Ref, useState } from "react";
import { useText } from "../../../core/environment";

interface Props {
  ref?: Ref<HTMLInputElement>;
  value: string;
  onChange: (value: string) => void;
  /** When what stands above it says it already. */
  hideLabel?: boolean;
  error?: string | undefined;
  readOnly?: boolean;
}

export function PasswordField(props: Props) {
  const { t } = useText();
  const [shown, setShown] = useState(false);
  return (
    <TextField
      {...props}
      data-initial-focus
      label={t("operations.archive.password")}
      type={shown ? "text" : "password"}
      // Neither kept nor offered by the browser component.
      autoComplete="off"
      end={
        // The field keeps the keyboard.
        <span onPointerDown={(event) => event.preventDefault()}>
          <IconButton
            icon={shown ? EyeSlash : Eye}
            label={t(`operations.archive.password${shown ? "Hide" : "Show"}`)}
            onClick={() => setShown(!shown)}
          />
        </span>
      }
    />
  );
}
