import { SquaresFour } from "@phosphor-icons/react";
import { defineFeature } from "../../core/feature";
import { later, laterIcons } from "../../core/later";
import { useSettings } from "../../core/settings";
import { useFolder } from "../folder/store";
import { viewCommand } from "../folder/views";
import {
  ARRANGEMENT,
  arrange,
  DEFAULT_SIZE,
  isShown,
  type PictureArrangement,
  SIZE,
  SIZES,
  setSize,
  sizeNow,
  VIEW,
} from "./store";

const icon = laterIcons(() => import("./icons"));

const arrangeAs = (
  id: string,
  arrangement: PictureArrangement,
  name: "Rows" | "Columns" | "SquaresFour",
) => ({
  id,
  icon: icon(name),
  watch: [useFolder, useSettings],
  enabled: isShown,
  run: () => arrange(arrangement),
});

export default defineFeature({
  id: "gallery",
  folderViews: [
    {
      id: VIEW,
      icon: SquaresFour,
      order: 2,
      component: later(() => import("./gallery-view").then((m) => m.GalleryView)),
    },
  ],
  slots: { toolbar: later(() => import("./tools").then((m) => m.GalleryTools)) },
  settings: { [SIZE]: DEFAULT_SIZE, [ARRANGEMENT]: "rows" },
  commands: [
    viewCommand("gallery.showAsGallery", VIEW, SquaresFour, "Ctrl+2"),
    {
      id: "gallery.larger",
      icon: icon("Plus"),
      // The plus key needs Shift on most keyboards; the last one is that of the number pad.
      shortcuts: ["Ctrl++", "Ctrl+=", "Ctrl+Shift++"],
      watch: [useFolder, useSettings],
      enabled: () => isShown() && sizeNow() < SIZES - 1,
      run: () => setSize(sizeNow() + 1),
    },
    {
      id: "gallery.smaller",
      icon: icon("Minus"),
      shortcuts: ["Ctrl+-"],
      watch: [useFolder, useSettings],
      enabled: () => isShown() && sizeNow() > 0,
      run: () => setSize(sizeNow() - 1),
    },
    {
      id: "gallery.usualSize",
      icon: icon("ArrowCounterClockwise"),
      shortcuts: ["Ctrl+0"],
      watch: [useFolder, useSettings],
      enabled: isShown,
      run: () => setSize(DEFAULT_SIZE),
    },
    arrangeAs("gallery.arrangeAsRows", "rows", "Rows"),
    arrangeAs("gallery.arrangeAsMasonry", "masonry", "Columns"),
    arrangeAs("gallery.arrangeAsGrid", "grid", "SquaresFour"),
  ],
});
