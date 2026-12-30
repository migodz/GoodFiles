import { GlyphSprite, Tooltips } from "@goodfiles/kit";
import type { ComponentType, ReactNode } from "react";
import { Questions } from "./confirm";
import { useReplacement } from "./content";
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
  const Replacement = useReplacement(place);
  if (Replacement) return <Replacement key={tab.id} />;
  return Page ? <Page key={tab.id} place={place} /> : fallback;
}

export function App({ frame: Frame }: { frame: ComponentType }) {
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
