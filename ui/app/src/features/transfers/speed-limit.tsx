import { Button, Menu, Popover, TextField } from "@goodfiles/kit";
import { CaretDown, Gauge } from "@phosphor-icons/react";
import { useEffect, useRef, useState } from "react";
import { call } from "../../core/bridge";
import { useText } from "../../core/environment";
import { showError } from "../../core/notice";
import css from "./speed-limit.module.css";
import { useWords } from "./words";

const MB = 1024 ** 2;
const CHOICES = [10, 50, 100];

/** How fast all transfers together may be. */
export function SpeedLimit() {
  const { t } = useText();
  const words = useWords();
  /** `undefined` until it is known. */
  const [limit, setLimit] = useState<number | null | undefined>(undefined);
  const [open, setOpen] = useState<"menu" | "custom" | null>(null);
  const button = useRef<HTMLSpanElement>(null);
  useEffect(() => {
    call("ops.speedLimit").then(({ bytesPerSecond }) => setLimit(bytesPerSecond), showError);
  }, []);

  const change = (next: number | null) => {
    const before = limit;
    setLimit(next);
    call("ops.setSpeedLimit", { bytesPerSecond: next }).catch((error) => {
      setLimit(before);
      showError(error);
    });
  };
  const nameOf = (value: number | null) =>
    value === null
      ? t("transfers.limit.none")
      : t("transfers.limit.value", { speed: words.speed(value) });
  const anchor = button.current;
  const custom = limit && !CHOICES.includes(limit / MB) ? limit : null;
  return (
    <span ref={button}>
      <Button
        icon={Gauge}
        disabled={limit === undefined}
        aria-haspopup="menu"
        aria-expanded={open !== null}
        onClick={() => setOpen("menu")}
      >
        {nameOf(limit ?? null)}
        <CaretDown size={11} aria-hidden />
      </Button>
      {open === "menu" && anchor && (
        <Menu
          label={t("transfers.limit.title")}
          anchor={anchor}
          align="end"
          start="chosen"
          onClose={() => setOpen((now) => (now === "menu" ? null : now))}
          entries={[
            ...[null, ...CHOICES.map((choice) => choice * MB), ...(custom ? [custom] : [])].map(
              (value) => ({
                id: String(value),
                label: nameOf(value),
                checked: value === limit,
                onSelect: () => change(value),
              }),
            ),
            {
              id: "custom",
              label: t("transfers.limit.custom"),
              onSelect: () => setOpen("custom"),
            },
          ]}
        />
      )}
      {open === "custom" && anchor && (
        <Popover
          label={t("transfers.limit.customTitle")}
          anchor={anchor}
          align="end"
          width={264}
          byKey
          onClose={() => setOpen((now) => (now === "custom" ? null : now))}
        >
          {(close) => (
            <CustomLimit
              start={custom ? Math.round(custom / MB) : null}
              onBack={() => setOpen("menu")}
              onApply={(value) => {
                change(value * MB);
                close();
              }}
            />
          )}
        </Popover>
      )}
    </span>
  );
}

function CustomLimit(props: {
  start: number | null;
  onBack: () => void;
  onApply: (megabytes: number) => void;
}) {
  const { t } = useText();
  const [text, setText] = useState(props.start === null ? "" : String(props.start));
  const [checked, setChecked] = useState(false);
  const value = /^\d{1,6}$/.test(text.trim()) ? Number(text) : 0;
  const apply = () => {
    setChecked(true);
    if (value >= 1) props.onApply(value);
  };
  return (
    // biome-ignore lint/a11y/noStaticElementInteractions: Esc goes back to the menu
    <div
      className={css.custom}
      onKeyDown={(event) => {
        if (event.key !== "Escape" || event.nativeEvent.isComposing) return;
        event.preventDefault();
        event.stopPropagation();
        props.onBack();
      }}
    >
      <strong className={css.title}>{t("transfers.limit.customTitle")}</strong>
      <TextField
        label={t("transfers.limit.customLabel")}
        inputMode="numeric"
        value={text}
        onChange={(next) => {
          setText(next);
          setChecked(false);
        }}
        onSubmit={apply}
        error={checked && value < 1 ? t("transfers.limit.invalid") : undefined}
      />
      <Button variant="primary" onClick={apply}>
        {t("transfers.limit.apply")}
      </Button>
    </div>
  );
}
