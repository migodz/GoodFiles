import { type Icon, Pause, Play } from "@phosphor-icons/react";
import { forwardRef } from "react";

/** Filled, because the outlines of these two are hard to tell apart at this size. */
const filled = (Glyph: Icon): Icon =>
  forwardRef(function Filled(props, ref) {
    return <Glyph ref={ref} weight="fill" {...props} />;
  });

export const PauseFilled = filled(Pause);
export const PlayFilled = filled(Play);
