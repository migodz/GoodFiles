import { later } from "../../core/later";
import { useOpened } from "./opened";

const OpenedTagMenu = later(() => import("./tag-menu").then((m) => m.OpenedTagMenu));

export const Overlay = () => useOpened(({ opened }) => opened !== null) && <OpenedTagMenu />;
