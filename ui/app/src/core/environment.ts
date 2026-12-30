// Language, theme and accessibility of the running interface.
import type { AppInfo } from "@goodfiles/contracts";
import { type Catalog, type Locale, resolveLocale, Translator } from "@goodfiles/i18n";
import { create } from "zustand";
import { call, on } from "./bridge";
import { startParams } from "./params";

const files = import.meta.glob<Catalog>(["./messages/*.json", "../features/*/messages/*.json"], {
  import: "default",
});

export async function loadCatalog(locale: Locale): Promise<Catalog> {
  const names = Object.keys(files).filter((name) => name.endsWith(`/${locale}.json`));
  return Object.assign({}, ...(await Promise.all(names.map((name) => files[name]?.()))));
}

interface Environment {
  info: AppInfo | null;
  translator: Translator;
}

export const useEnvironment = create<Environment>(() => ({
  info: null,
  translator: new Translator("en", {}),
}));

async function apply(info: AppInfo): Promise<void> {
  const locale = resolveLocale([startParams.lang ?? info.locale]);
  const current = useEnvironment.getState().translator;
  const translator =
    current.locale === locale && useEnvironment.getState().info
      ? current
      : new Translator(locale, await loadCatalog(locale));
  const root = document.documentElement;
  root.lang = locale;
  root.dataset.theme = startParams.theme ?? info.theme;
  useEnvironment.setState({ info, translator });
}

export async function loadEnvironment(): Promise<void> {
  on("app.environmentChanged", ({ info }) => void apply(info));
  await apply(await call("app.getInfo"));
}

/** `t` and the number, size and date formats of the current language. */
export const useText = (): Translator => useEnvironment((state) => state.translator);
