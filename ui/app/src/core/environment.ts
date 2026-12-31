// Language, theme and accessibility of the running interface.
import type { AppInfo } from "@goodfiles/contracts";
import { type Catalog, type Locale, resolveLocale, Translator } from "@goodfiles/i18n";
import { create } from "zustand";
import { call, on } from "./bridge";
import { showError } from "./notice";
import { startParams } from "./params";
import { useSettings } from "./settings";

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

/** What was chosen in the settings, or `undefined` where Windows decides. */
function chosen(key: string): string | undefined {
  const value = useSettings.getState()[key];
  return typeof value === "string" && value !== "system" ? value : undefined;
}

const stillMotion = () => matchMedia("(prefers-reduced-motion: reduce)");
let last = 0;

async function apply(info: AppInfo): Promise<void> {
  const own = ++last;
  const locale = resolveLocale([startParams.lang ?? chosen("settings.language") ?? info.locale]);
  const { translator: current, info: before } = useEnvironment.getState();
  const translator =
    current.locale === locale && before
      ? current
      : new Translator(locale, await loadCatalog(locale));
  // Something has changed again while the messages were read.
  if (own !== last) return;
  const motion = chosen("settings.reduceMotion");
  const root = document.documentElement;
  root.lang = locale;
  const theme = startParams.theme ?? chosen("settings.theme") ?? info.theme;
  if (root.dataset.theme !== theme) {
    // All colours change in the same frame, instead of each at its own pace.
    root.dataset.motion = "reduced";
    root.dataset.theme = theme;
    getComputedStyle(root).getPropertyValue("color");
  }
  // Without the attribute, styles are found faster. That counts when all files are selected.
  if (motion ? motion === "on" : stillMotion().matches) root.dataset.motion = "reduced";
  else delete root.dataset.motion;
  useEnvironment.setState({ info, translator });
}

/** Waits for the settings, so that nothing is drawn in the wrong language or colours. */
export async function loadEnvironment(settings: Promise<void>): Promise<void> {
  // Windows can change while the rest is read.
  let info: AppInfo | null = null;
  let ready = false;
  const again = () => {
    if (ready && info) apply(info).catch(showError);
  };
  on("app.environmentChanged", (changed) => {
    info = changed.info;
    again();
  });
  const asked = call("app.getInfo").then((answer) => {
    info ??= answer;
    // Most people have the language of Windows. Its messages come while the settings are read.
    loadCatalog(resolveLocale([startParams.lang ?? info.locale])).catch(() => {});
    return info;
  });
  const [first] = await Promise.all([asked, settings]);
  ready = true;
  await apply(info ?? first);
  stillMotion().addEventListener("change", again);
  useSettings.subscribe((now, before) => {
    const keys = ["settings.theme", "settings.language", "settings.reduceMotion"];
    if (keys.some((key) => now[key] !== before[key])) again();
  });
}

/** `t` and the number, size and date formats of the current language. */
export const useText = (): Translator => useEnvironment((state) => state.translator);
