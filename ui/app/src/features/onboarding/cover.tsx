import { keepTabInside, openOnTop } from "@goodfiles/kit";
import { type KeyboardEvent, useEffect, useLayoutEffect, useRef, useState } from "react";
import { keepFocus } from "../../core/focus";
import css from "./cover.module.css";
import { useFirstUse } from "./first-use";

/** Covers the window until the first use is over. Nothing behind it can be reached. */
export function Cover() {
  const [drawn, setDrawn] = useState(useFirstUse.getState().open);
  return drawn && <Shown onGone={() => setDrawn(false)} />;
}

function Shown({ onGone }: { onGone: () => void }) {
  const { open, Steps } = useFirstUse();
  const dialog = useRef<HTMLDialogElement>(null);

  useLayoutEffect(() => {
    if (!dialog.current || !open) return;
    const close = openOnTop(dialog.current);
    return () => {
      close();
      keepFocus();
    };
  }, [open]);
  useEffect(() => {
    if (open) return;
    const fading = dialog.current?.getAnimations().map((animation) => animation.finished) ?? [];
    void Promise.allSettled(fading).then(onGone);
  }, [open, onGone]);

  const onKeyDown = (event: KeyboardEvent<HTMLDialogElement>) => {
    if (event.defaultPrevented) return;
    // The browser would close it. Leaving is a choice of its own.
    if (event.key === "Escape") event.preventDefault();
    else keepTabInside(event);
  };
  return (
    <dialog
      ref={dialog}
      className={css.cover}
      aria-labelledby="onboarding-title"
      onKeyDown={onKeyDown}
      onCancel={(event) => event.preventDefault()}
    >
      {Steps && <Steps />}
    </dialog>
  );
}
