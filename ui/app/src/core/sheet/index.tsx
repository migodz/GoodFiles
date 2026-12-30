// Shows the components of the kit in all their states, for screenshots and reviews. Only the
// build with sample data contains it: `?sheet=<name>` opens `<name>.sheet.tsx`.
import { GlyphSprite, Tooltips } from "@goodfiles/kit";
import type { ComponentType, ReactNode } from "react";
import { useEnvironment } from "../environment";
import css from "./sheet.module.css";

const files = import.meta.glob<{ default: ComponentType }>("./*.sheet.tsx");

export async function loadSheet(name: string): Promise<ComponentType> {
  const load = files[`./${name}.sheet.tsx`];
  if (!load) throw new Error(`There is no sheet ${name}`);
  const { default: Content } = await load();
  return () => (
    <>
      <GlyphSprite />
      <main className={css.sheet}>
        <Content />
      </main>
      <Tooltips />
    </>
  );
}

/** Sample text in the current language. It is not part of the product, so it stays here. */
export const useSample = <T,>(samples: { "zh-CN": T; en: T }): T =>
  samples[useEnvironment((state) => state.translator.locale)];

export function Section({ title, children }: { title: string; children: ReactNode }) {
  return (
    <section className={css.section}>
      <h2 className={css.heading}>{title}</h2>
      {children}
    </section>
  );
}

/** One line of a section, with the name of what it shows. */
export function Line({ name, children }: { name?: string; children: ReactNode }) {
  return (
    <div className={css.line}>
      {name !== undefined && <span className={css.name}>{name}</span>}
      {children}
    </div>
  );
}
