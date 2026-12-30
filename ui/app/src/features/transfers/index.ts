import { defineFeature } from "../../core/feature";
import { TransfersPage } from "./transfers-page";

export default defineFeature({ id: "transfers", pages: { transfers: TransfersPage } });
