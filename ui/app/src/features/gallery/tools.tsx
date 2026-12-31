// The right part of the view bar while a folder is shown as a gallery.
import { IconButton, MenuButton, type MenuEntry, Slider } from "@goodfiles/kit";
import { DotsThree, Image } from "@phosphor-icons/react";
import { useSyncExternalStore } from "react";
import { commandEntry } from "../../core/command-items";
import { useText } from "../../core/environment";
import { useSettings } from "../../core/settings";
import { useFolderView } from "../folder/views";
import {
  ARRANGEMENTS,
  arrange,
  DEFAULT_SIZE,
  SIZE,
  SIZES,
  setSize,
  useArrangement,
  useContents,
  VIEW,
  validSize,
} from "./store";
import css from "./tools.module.css";

/** Of the window. Below it there is no room for the slider beside the arrangements. */
const wide = matchMedia("(min-width: 1360px)");
const watchWide = (changed: () => void) => {
  wide.addEventListener("change", changed);
  return () => wide.removeEventListener("change", changed);
};

export function GalleryTools() {
  const shown = useFolderView()?.id === VIEW;
  return shown && <Tools />;
}

function Tools() {
  const { t } = useText();
  const { pictures } = useContents();
  const arrangement = useArrangement();
  const isWide = useSyncExternalStore(watchWide, () => wide.matches);
  return (
    <>
      {(isWide || !pictures) && <SizeSlider />}
      {pictures && (
        <span className={css.arrangements}>
          {ARRANGEMENTS.map((each) => (
            <button
              key={each}
              type="button"
              className={css.arrangement}
              aria-pressed={each === arrangement}
              onClick={() => arrange(each)}
            >
              {t(`gallery.${each}`)}
            </button>
          ))}
        </span>
      )}
      {pictures && !isWide && <More />}
    </>
  );
}

function SizeSlider() {
  const { t } = useText();
  const size = validSize(useSettings((all) => all[SIZE]));
  return (
    <span className={css.size}>
      <Image size={14} aria-hidden />
      <span className={css.slider}>
        <Slider
          size="small"
          label={t("gallery.size")}
          min={0}
          max={SIZES - 1}
          initial={DEFAULT_SIZE}
          value={size}
          valueText={t("gallery.sizeStep", { step: size + 1, steps: SIZES })}
          onChange={setSize}
        />
      </span>
      <Image size={20} aria-hidden />
    </span>
  );
}

/** What the slider does, where there is no room for it. */
function More() {
  const { t } = useText();
  // Drawn again when a step is no longer possible.
  useSettings((all) => all[SIZE]);
  const entries: MenuEntry[] = [
    { heading: t("gallery.size") },
    commandEntry("gallery.larger", t),
    commandEntry("gallery.smaller", t),
    commandEntry("gallery.usualSize", t),
  ];
  return (
    <MenuButton label={t("gallery.more")} entries={entries}>
      {(trigger) => <IconButton icon={DotsThree} label={t("gallery.more")} {...trigger} />}
    </MenuButton>
  );
}
