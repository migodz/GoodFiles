import type { Location } from "@goodfiles/contracts";
import {
  ArrowsLeftRight,
  Clock,
  GearSix,
  HardDrive,
  HardDrives,
  House,
  type Icon,
  MagnifyingGlass,
  Tag,
  Trash,
} from "@phosphor-icons/react";
import type { PlaceKind } from "../../core/navigation";

/** Folders have a coloured picture instead, except drives. */
export const placeIcons: Record<Exclude<PlaceKind, "folder">, Icon> = {
  home: House,
  recent: Clock,
  transfers: ArrowsLeftRight,
  recycleBin: Trash,
  settings: GearSix,
  search: MagnifyingGlass,
  tag: Tag,
  tags: Tag,
};

export const locationIcon = ({ kind }: Location): Icon =>
  kind === "network" ? HardDrives : HardDrive;
