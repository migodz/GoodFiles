import { GlyphSprite, Tooltips } from "@goodfiles/kit";
import type { ComponentType, ReactNode } from "react";
import { useShortcutChanges } from "./commands";
import { Questions } from "./confirm";
import { features, pageOf, type Slot } from "./feature";
import { placeOf, useActiveTab } from "./navigation";
import { Notices } from "./notices";

const slotComponents = (slot: Slot) =>
  features().flatMap((feature) => {
    const Component = feature.slots?.[slot];
    return Component ? [{ id: feature.id, Component }] : [];
  });

/** Everything that features add at one position. */
export function SlotContent({ name }: { name: Slot }) {
  return slotComponents(name).map(({ id, Component }) => <Component key={id} />);
}

/** The page of the active tab, or `fallback` when no feature provides it. */
export function CurrentPage({ fallback }: { fallback: ReactNode }) {
  const tab = useActiveTab();
  const place = placeOf(tab);
  const Page = pageOf(place.kind);
  return Page ? <Page key={tab.id} place={place} /> : fallback;
}

export function App({ frame: Frame }: { frame: ComponentType }) {
  // Tooltips and buttons everywhere name shortcuts.
  useShortcutChanges();
  return (
    <>
      <GlyphSprite />
      <Frame />
      <SlotContent name="overlay" />
      <Questions />
      <Notices />
      <Tooltips />
    </>
  );
}
