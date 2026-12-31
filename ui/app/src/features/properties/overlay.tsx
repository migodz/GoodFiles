import { later } from "../../core/later";
import { useAskedFor } from "./asked";

const PropertiesDialog = later(
  () => import("./properties-dialog").then((m) => m.PropertiesDialog),
  () => useAskedFor.setState({ once: false }),
);

export const Overlay = () => useAskedFor((state) => state.once) && <PropertiesDialog />;
