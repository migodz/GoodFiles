/// <reference types="vite/client" />
import "react";

/** `__MOCK__` is true in builds that carry sample data. */
declare global {
  const __MOCK__: boolean;
}

declare module "react" {
  interface CSSProperties {
    [variable: `--${string}`]: string | number | undefined;
  }
}
