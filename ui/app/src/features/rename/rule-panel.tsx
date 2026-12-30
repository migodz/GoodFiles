import { Button, IconButton, MenuButton } from "@goodfiles/kit";
import { Plus, TextAa, X } from "@phosphor-icons/react";
import { useLayoutEffect, useRef, useState } from "react";
import { useStore } from "zustand";
import { useText } from "../../core/environment";
import { KeyGroup } from "../operations/key-group";
import { useReorder } from "../operations/reorder";
import { RuleCard } from "./rule-card";
import css from "./rule-panel.module.css";
import { LOOKS } from "./rule-words";
import { isAboutItem, RULE_KINDS, type SessionActions, type SessionStore } from "./session";

interface Props {
  session: SessionStore;
  actions: SessionActions;
  page: { apply: () => void; close: () => void };
}

export function RulePanel({ session, actions, page }: Props) {
  const { t } = useText();
  const { rules, open, changes, marks, gone, applying, unchecked } = useStore(session);
  const list = useRef<HTMLDivElement>(null);
  const area = useRef<HTMLDivElement>(null);
  const [moved, setMoved] = useState("");
  /** The rule that was opened last, or in which something was changed. */
  const editing = useRef(rules[0]?.id);

  const move = (id: number, by: number) => {
    const to = actions.move(id, by);
    const rule = rules.find((each) => each.id === id);
    if (to === null || !rule) return;
    setMoved(t("rename.moved", { name: t(LOOKS[rule.kind].title), index: to + 1 }));
  };
  const { dragged, handle } = useReorder(
    list,
    rules.map(({ id }) => id),
    move,
  );

  // When they do not all have room, only the options of one rule are shown.
  useLayoutEffect(() => {
    const element = area.current;
    if (!element) return;
    const fit = () => {
      const { open: now } = session.getState();
      if (now.size < 2 || element.scrollHeight <= element.clientHeight) return;
      const last = [...now].at(-1);
      const kept = now.has(editing.current ?? -1) ? editing.current : last;
      actions.setOpen(kept === undefined ? [] : [kept]);
    };
    const observer = new ResizeObserver(fit);
    observer.observe(element);
    if (list.current) observer.observe(list.current);
    fit();
    return () => observer.disconnect();
  }, [session, actions]);

  const add = (kind: (typeof RULE_KINDS)[number]) => {
    const id = actions.add(kind);
    editing.current = id;
    // Once the menu has given back the keyboard.
    setTimeout(() => {
      const card = list.current?.querySelector(`[data-rule="${id}"]`);
      card?.scrollIntoView({ block: "nearest" });
      card?.querySelector<HTMLElement>("input, [role='combobox']")?.focus();
    });
  };

  const some = marks.values().next().value;
  const blocked =
    some === undefined
      ? "rename.nothing"
      : [...marks.values()].every(isAboutItem)
        ? "rename.leaveOut"
        : "rename.fixFirst";
  return (
    <div className={css.panel}>
      <header className={css.head}>
        <TextAa size={18} aria-hidden />
        <h2 className={css.title}>{t("rename.title")}</h2>
        <IconButton icon={X} size={16} label={t("rename.close")} onClick={page.close} />
      </header>
      <div ref={area} className={css.area}>
        <h3 className={css.heading}>{t("rename.rules")}</h3>
        <div ref={list} className={css.rules}>
          {rules.map((rule, i) => (
            <RuleCard
              key={rule.id}
              rule={rule}
              session={session}
              open={open.has(rule.id)}
              dragged={dragged === rule.id}
              first={i === 0}
              handle={handle(rule.id)}
              onEdit={() => {
                editing.current = rule.id;
              }}
              onToggle={() => {
                editing.current = rule.id;
                const { open: now } = session.getState();
                const rest = [...now].filter((id) => id !== rule.id);
                actions.setOpen(now.has(rule.id) ? rest : [...rest, rule.id]);
              }}
              onChange={(spec) => actions.change(rule.id, spec)}
              onRemove={() => {
                actions.remove(rule.id);
                const next = rules[i + 1] ?? rules[i - 1];
                requestAnimationFrame(() => {
                  const card = next && list.current?.querySelector(`[data-rule="${next.id}"]`);
                  (card ?? area.current)?.querySelector<HTMLElement>("button")?.focus();
                });
              }}
              onMove={(by) => move(rule.id, by)}
            />
          ))}
        </div>
        <KeyGroup className={css.more}>
          <MenuButton
            label={t("rename.addRule")}
            entries={RULE_KINDS.map((kind) => ({
              id: kind,
              label: t(LOOKS[kind].title),
              icon: LOOKS[kind].icon,
              onSelect: () => add(kind),
            }))}
          >
            {(trigger) => (
              <Button variant="ghost" icon={Plus} {...trigger}>
                {t("rename.addRule")}
              </Button>
            )}
          </MenuButton>
        </KeyGroup>
      </div>
      {unchecked && (
        <p className={css.gone} role="alert">
          {t("rename.unchecked")}
        </p>
      )}
      {gone > 0 && (
        <p className={css.gone} role="alert">
          {t("rename.gone", { count: gone })}
        </p>
      )}
      <KeyGroup className={css.actions}>
        <Button
          variant="primary"
          size="large"
          disabled={!unchecked && (changes === 0 || marks.size > 0)}
          reason={t(blocked)}
          aria-busy={applying || undefined}
          onClick={page.apply}
        >
          {unchecked ? t("rename.checkAgain") : t("rename.apply", { count: changes })}
          <span className={css.keys}>Ctrl Enter</span>
        </Button>
        <Button size="large" onClick={page.close}>
          {t("rename.cancel")}
        </Button>
      </KeyGroup>
      {marks.size > 0 ? (
        <div className={css.hint}>
          <Button variant="ghost" onClick={actions.goToProblem}>
            {t("rename.nextProblem", { count: marks.size })}
          </Button>
        </div>
      ) : (
        <p className={css.hint}>{t("rename.undoHint", { shortcut: "Ctrl Z" })}</p>
      )}
      <span className={css.hidden} role="status">
        {moved}
      </span>
    </div>
  );
}
