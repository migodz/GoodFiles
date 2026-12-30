import { IconButton, tip } from "@goodfiles/kit";
import { CaretDown, CaretUp, DotsSixVertical, X } from "@phosphor-icons/react";
import { type HTMLAttributes, type KeyboardEvent, useId } from "react";
import { useStore } from "zustand";
import { useText } from "../../core/environment";
import { KeyGroup } from "../operations/key-group";
import css from "./rule-card.module.css";
import { RuleOptions } from "./rule-options";
import { LOOKS, summaryOf } from "./rule-words";
import type { Rule, RuleSpec } from "./rules";
import { type SessionStore, usesTaken } from "./session";

interface Props {
  rule: Rule;
  session: SessionStore;
  open: boolean;
  dragged: boolean;
  first: boolean;
  /** Listeners of the button that drags the rule. */
  handle: HTMLAttributes<HTMLElement>;
  onEdit: () => void;
  onToggle: () => void;
  onChange: (spec: RuleSpec) => void;
  onRemove: () => void;
  onMove: (by: number) => void;
}

export function RuleCard(props: Props) {
  const { rule, session, open, dragged, first, handle, onMove } = props;
  const { t } = useText();
  const taken = useStore(session, ({ items }) => usesTaken(items));
  const options = useId();
  const { title, icon: Glyph, color } = LOOKS[rule.kind];
  const summary = summaryOf(rule, t, taken);
  const Caret = open ? CaretUp : CaretDown;
  const onKeyDown = (event: KeyboardEvent<HTMLElement>) => {
    const by = { ArrowUp: -1, ArrowDown: 1 }[event.key];
    if (!by || !event.altKey || !event.shiftKey || event.ctrlKey) return;
    event.preventDefault();
    const { activeElement } = document;
    onMove(by);
    // Moving the card in the document takes the keyboard away from it.
    requestAnimationFrame(() => activeElement instanceof HTMLElement && activeElement.focus());
  };
  return (
    <div
      role="group"
      aria-label={t(title)}
      data-rule={rule.id}
      data-dragged={dragged || undefined}
      className={css.card}
      onKeyDown={onKeyDown}
      onFocus={props.onEdit}
    >
      <KeyGroup className={css.head}>
        <button
          type="button"
          className={css.toggle}
          aria-expanded={open}
          aria-controls={open ? options : undefined}
          onClick={props.onToggle}
        >
          <span className={css.plate} data-color={color}>
            <Glyph size={18} aria-hidden />
          </span>
          <span className={css.what}>
            <span className={css.name}>
              {t(title)}
              <Caret className={css.caret} size={12} aria-hidden />
            </span>
            <span className={css.summary} {...tip(summary, { cut: true })}>
              {summary}
            </span>
          </span>
        </button>
        <IconButton icon={X} size={15} label={t("rename.removeRule")} onClick={props.onRemove} />
        <span className={css.handle} {...handle}>
          <IconButton
            icon={DotsSixVertical}
            size={17}
            label={t("rename.drag")}
            shortcut="Alt+Shift+↑↓"
          />
        </span>
      </KeyGroup>
      {open && (
        <div id={options} className={css.options}>
          <RuleOptions rule={rule} first={first} onChange={props.onChange} />
        </div>
      )}
    </div>
  );
}
