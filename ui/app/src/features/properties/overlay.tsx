import { later } from "../../core/later";
import { useAskedFor } from "./asked";

const PropertiesDialog = later(() => import("./properties-dialog").then((m) => m.PropertiesDialog));

export const Overlay = () => useAskedFor((state) => state.once) && <PropertiesDialog />;
