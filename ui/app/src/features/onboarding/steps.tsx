import { Button, firstField, play, ScrollArea } from "@goodfiles/kit";
import { type ComponentType, type KeyboardEvent, useEffect, useLayoutEffect, useRef } from "react";
import { shortcutOf } from "../../core/commands";
import { useText } from "../../core/environment";
import { usesKeyboard } from "../../core/focus";
import { AiStep } from "./ai-step";
import { AppearanceStep } from "./appearance-step";
import { LocationsStep } from "./locations-step";
import css from "./steps.module.css";
import { finish, goTo, LAST_STEP, prepare, useOnboarding } from "./store";
import { WindowButtons } from "./window-buttons";

const steps: Record<number, { name: string; Content: ComponentType }> = {
  1: { name: "appearance", Content: AppearanceStep },
  2: { name: "index", Content: LocationsStep },
  3: { name: "ai", Content: AiStep },
};

/** What Enter does something else on. */
const OWN_ENTER = "button, [role='option'], [role='listbox']";

export function Steps() {
  const { t } = useText();
  const step = useOnboarding((state) => state.step);
  const { name, Content } = steps[step] ?? { name: "appearance", Content: AppearanceStep };
  const page = useRef<HTMLDivElement>(null);
  const scroller = useRef<HTMLDivElement>(null);
  const main = useRef<HTMLDivElement>(null);
  const before = useRef(step);
  useEffect(prepare, []);

  useLayoutEffect(() => {
    if (!page.current || !main.current) return;
    scroller.current?.scrollTo(0, 0);
    const first = firstField(page.current) ?? firstField(main.current);
    // The ring would otherwise be there from the start, before any key was pressed.
    first?.focus({ preventScroll: true, focusVisible: usesKeyboard() } as FocusOptions);
    const by = Math.sign(step - before.current);
    before.current = step;
    if (by) play(page.current, { opacity: 0, translate: `${by * 16}px 0` });
  }, [step]);

  const next = () => (step < LAST_STEP ? goTo(step + 1) : finish(true));
  const onKeyDown = (event: KeyboardEvent) => {
    if (shortcutOf(event.nativeEvent) === "Alt+F4") {
      event.preventDefault();
      finish(false);
      return;
    }
    if (event.key !== "Enter" || event.defaultPrevented || event.nativeEvent.isComposing) return;
    // A key that is still held does not go through all steps.
    if (event.repeat || (event.target as Element).closest(OWN_ENTER)) return;
    event.preventDefault();
    next();
  };
  return (
    // biome-ignore lint/a11y/noStaticElementInteractions: Enter presses the main button
    <div className={css.window} onKeyDown={onKeyDown}>
      <WindowButtons />
      <div
        ref={page}
        role="group"
        aria-labelledby="onboarding-title"
        aria-describedby="onboarding-description"
        className={css.page}
      >
        <h1 id="onboarding-title" className={css.title}>
          {t(`onboarding.${name}Title`)}
        </h1>
        <p id="onboarding-description" className={css.description}>
          {t(`onboarding.${name}Description`)}
        </p>
        <ScrollArea scroller={scroller} className={css.content}>
          <Content />
          <div className={css.fade} />
        </ScrollArea>
      </div>
      <div className={css.footer}>
        <Position step={step} />
        {step < LAST_STEP && (
          <button type="button" className={css.skip} onClick={() => finish(false)}>
            {t("onboarding.skip")}
          </button>
        )}
        {step > 1 && (
          <Button size="large" onClick={() => goTo(step - 1)}>
            {t("onboarding.back")}
          </Button>
        )}
        <div ref={main}>
          <Button size="large" variant="primary" onClick={next}>
            {t(step < LAST_STEP ? "onboarding.continue" : "onboarding.start")}
          </Button>
        </div>
      </div>
    </div>
  );
}

function Position({ step }: { step: number }) {
  const { t } = useText();
  return (
    <div
      role="img"
      aria-label={t("onboarding.stepOf", { step, total: LAST_STEP })}
      className={css.position}
    >
      {Object.keys(steps).map((each) => (
        <span key={each} className={css.dot} data-current={Number(each) === step || undefined} />
      ))}
    </div>
  );
}
