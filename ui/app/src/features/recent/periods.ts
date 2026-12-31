// Spans of time that reach until now, for the filter and for clearing the list.

export type Period = "lastHour" | "today" | "last7Days" | "last30Days";

const HOUR = 3_600_000;
const HOURS = { lastHour: 1, last7Days: 7 * 24, last30Days: 30 * 24 };

/** When a period began. They are counted back from now, only today begins at midnight. */
export const startOf = (period: Period, now: Date): number =>
  period === "today"
    ? new Date(now.getFullYear(), now.getMonth(), now.getDate()).getTime()
    : now.getTime() - HOURS[period] * HOUR;
