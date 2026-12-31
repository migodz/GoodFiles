import { defineFeature } from "../../core/feature";
import { later } from "../../core/later";

const TransfersPage = later(() => import("./transfers-page").then((m) => m.TransfersPage));

export default defineFeature({ id: "transfers", pages: { transfers: TransfersPage } });
