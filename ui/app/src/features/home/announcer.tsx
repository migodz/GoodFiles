import type { MessageValues } from "@goodfiles/i18n";
import { create } from "zustand";
import { useText } from "../../core/environment";
import css from "./announcer.module.css";

const useAnnouncement = create<{ text: string; values: MessageValues; count: number }>(() => ({
  text: "",
  values: {},
  count: 0,
}));

/** Says something to people who use a screen reader, when everyone else can see it. */
export const announce = (text: string, values: MessageValues = {}): void =>
  useAnnouncement.setState(({ count }) => ({ text, values, count: count + 1 }));

export function Announcer() {
  const { t } = useText();
  const { text, values, count } = useAnnouncement();
  return (
    <div role="status" className={css.announcer}>
      {/* Another element each time, so that the same words are read out again. */}
      {text && <span key={count}>{t(text, values)}</span>}
    </div>
  );
}
