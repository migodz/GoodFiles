import { FileGlyph } from "@goodfiles/kit";
import { useId } from "react";
import { call } from "../../core/bridge";
import { useText } from "../../core/environment";
import { locationOf, useLocations } from "../../core/locations";
import { showError } from "../../core/notice";
import { PathText } from "./path-text";
import css from "./place-field.module.css";

interface Props {
  label: string;
  path: string;
  /** Where the files are. The drive is only named when it is another one. */
  from: string;
  onChange: (path: string) => void;
}

/** Shows a folder. A press anywhere on it asks for another one. */
export function PlaceField({ label, path, from, onChange }: Props) {
  const { t } = useText();
  const locations = useLocations((state) => state.items);
  const id = useId();
  const pick = async () => {
    const picked = await call("shell.pick", {
      kind: "folder",
      suggestedName: null,
      extensions: [],
    });
    if (picked.path) onChange(picked.path);
  };
  return (
    <div>
      <span id={id} className={css.label}>
        {label}
      </span>
      <button
        type="button"
        id={`${id}-button`}
        className={css.field}
        aria-labelledby={`${id} ${id}-button`}
        onClick={() => void pick().catch(showError)}
      >
        <FileGlyph kind="folder" size={18} />
        <PathText
          path={path}
          withDrive={locationOf(path, locations) !== locationOf(from, locations)}
        />
        <span className={css.change}>{t("operations.archive.change")}</span>
      </button>
    </div>
  );
}
