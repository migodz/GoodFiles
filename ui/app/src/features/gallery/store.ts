// How the gallery is shown: the size, and for each folder the arrangement of its pictures.
import type { Listing } from "@goodfiles/contracts";
import { useMemo } from "react";
import { create } from "zustand";
import { setSetting, useSettings } from "../../core/settings";
import { useFolder } from "../folder/store";
import { currentView } from "../folder/views";
import type { Arrangement } from "./layout";

export const VIEW = "gallery.gallery";
export const SIZES = 5;
export const DEFAULT_SIZE = 2;
export const SIZE = "gallery.size";
/** For folders in which none was chosen. */
export const ARRANGEMENT = "gallery.arrangement";

/** What can be chosen for a folder with pictures. */
export type PictureArrangement = Exclude<Arrangement, "files">;

export const ARRANGEMENTS: readonly PictureArrangement[] = ["rows", "masonry", "grid"];

interface GalleryState {
  /** Chosen for a folder, by its path. */
  arrangements: ReadonlyMap<string, PictureArrangement>;
}

export const useGallery = create<GalleryState>(() => ({ arrangements: new Map() }));

export const isShown = (): boolean =>
  useFolder.getState().listing !== null && currentView()?.id === VIEW;

/** A stored setting can be anything. */
export const validSize = (size: unknown): number =>
  typeof size === "number" ? Math.min(Math.max(Math.round(size), 0), SIZES - 1) : DEFAULT_SIZE;

export const sizeNow = (): number => validSize(useSettings.getState()[SIZE]);

/** Beyond the smallest and the largest, nothing happens. */
export function setSize(size: number): void {
  const next = validSize(size);
  if (next !== sizeNow()) void setSetting(SIZE, next);
}

export function arrangementFor(chosen: string | undefined, usual: unknown): PictureArrangement {
  const known = (name: unknown) => ARRANGEMENTS.find((each) => each === name);
  return known(chosen) ?? known(usual) ?? "rows";
}

export function useArrangement(): PictureArrangement {
  const path = useFolder((folder) => folder.path);
  const chosen = useGallery(({ arrangements }) => arrangements.get(path ?? ""));
  const usual = useSettings((all) => all[ARRANGEMENT]);
  return arrangementFor(chosen, usual);
}

export function arrange(arrangement: PictureArrangement): void {
  const { path } = useFolder.getState();
  if (path === null) return;
  useGallery.setState(({ arrangements }) => ({
    arrangements: new Map(arrangements).set(path, arrangement),
  }));
}

/** Folders stand at the beginning when they are sorted before the files. */
export function leadingFolders(listing: Listing, foldersFirst: boolean): number {
  if (!foldersFirst) return 0;
  let [from, to] = [0, listing.rows];
  while (from < to) {
    const middle = (from + to) >> 1;
    if (listing.entryAt(middle)?.kind === "folder") from = middle + 1;
    else to = middle;
  }
  return from;
}

/** Rows that are looked at to tell what a folder contains, evenly distributed. */
const SAMPLE = 500;

/** Whether more than half of the files are pictures. */
export function mostlyPictures(listing: Listing, folders: number): boolean {
  const files = listing.rows - folders;
  const looked = Math.min(files, SAMPLE);
  let pictures = 0;
  let others = 0;
  for (let i = 0; i < looked; i++) {
    const kind = listing.entryAt(folders + Math.floor((i * files) / looked))?.kind;
    if (kind === "image") pictures++;
    else if (kind !== "folder") others++;
  }
  return pictures > others;
}

/** What the folder on screen contains, as far as it decides how it is shown. */
export function useContents(): { folders: number; pictures: boolean } {
  const { listing, version, view } = useFolder();
  // biome-ignore lint/correctness/useExhaustiveDependencies: `version` stands for the rows
  return useMemo(() => {
    if (!listing) return { folders: 0, pictures: false };
    const folders = leadingFolders(listing, view.foldersFirst);
    return { folders, pictures: mostlyPictures(listing, folders) };
  }, [listing, version, view.foldersFirst]);
}
