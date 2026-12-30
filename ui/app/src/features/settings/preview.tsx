import type { CacheInfo, FileKind } from "@goodfiles/contracts";
import { Button, FileGlyph, Switch, tip } from "@goodfiles/kit";
import { Play } from "@phosphor-icons/react";
import { type ReactNode, useEffect, useState } from "react";
import { call, HostError } from "../../core/bridge";
import { useText } from "../../core/environment";
import { showError, showNotice } from "../../core/notice";
import { setSetting, useSetting } from "../../core/settings";
import { previewTypes, storedAs } from "./entries";
import own from "./preview.module.css";
import { SelectSetting, SettingRow, SettingsGroup, SettingsPage } from "./rows";
import { Sample } from "./samples";
import { StoredSegments, StoredSwitch } from "./stored-settings";

export default function Preview() {
  return (
    <SettingsPage row={49} gap={12}>
      <SettingsGroup>
        <StoredSwitch name="settings.preview.showPanel" command="preview.toggle" />
        <StoredSegments name="settings.preview.space" />
        <StoredSegments name="settings.preview.openImages" />
      </SettingsGroup>
      <SettingsGroup
        title="settings.preview.sectionTypes"
        description="settings.preview.typesDescription"
      >
        {previewTypes.map((name) => (
          <TypeRow key={name} name={name} />
        ))}
      </SettingsGroup>
      <SettingsGroup title="settings.preview.sectionPlayback">
        <Autoplay />
        <NetworkLimit />
        <Cache />
      </SettingsGroup>
    </SettingsPage>
  );
}

type TypeName = (typeof previewTypes)[number];

const glyph = (kind: FileKind) => <FileGlyph kind={kind} size={28} />;

const pictures: Record<TypeName, ReactNode> = {
  "settings.preview.images": (
    <span className={own.photo}>
      <Sample name="lake" width={28} height={28} />
    </span>
  ),
  "settings.preview.documents": glyph("document"),
  "settings.preview.media": (
    <span className={own.photo}>
      <Sample name="beam" width={28} height={28} />
      <span className={own.play}>
        <Play size={13} weight="fill" />
      </span>
    </span>
  ),
  "settings.preview.code": glyph("code"),
  "settings.preview.archives": glyph("archive"),
  "settings.preview.fonts": (
    <span className={own.font} lang="zh-CN">
      永
    </span>
  ),
};

/** One kind of files. The explanation stands beside the name, because it is short. */
function TypeRow({ name }: { name: TypeName }) {
  const { t } = useText();
  const setting = storedAs[name];
  const checked = useSetting<boolean | undefined>(setting);
  if (checked === undefined) return null;
  const control = `${name}.switch`;
  return (
    <div id={name} className={own.type}>
      <span className={own.picture} aria-hidden="true">
        {pictures[name]}
      </span>
      <label htmlFor={control} className={own.name}>
        {t(`${name}.title`)}
      </label>
      <label
        htmlFor={control}
        id={`${name}.note`}
        className={own.note}
        {...tip(t(`${name}.description`), { cut: true })}
      >
        {t(`${name}.description`)}
      </label>
      <Switch
        id={control}
        label={t(`${name}.title`)}
        checked={checked}
        onChange={(on) => void setSetting(setting, on)}
        describedBy={`${name}.note`}
      />
    </div>
  );
}

function Autoplay() {
  const media = useSetting<boolean | undefined>(storedAs["settings.preview.media"]);
  return (
    <StoredSegments
      name="settings.preview.autoplay"
      unavailable={media === false && "settings.unavailable.mediaPreview"}
    />
  );
}

const MB = 1024 * 1024;
/** In MB. 0 is no limit. */
const LIMITS = [10, 50, 100, 500, 1024, 0];

function NetworkLimit() {
  const { t, bytes } = useText();
  const name = "settings.preview.networkLimit";
  return (
    <SelectSetting
      name={name}
      setting={storedAs[name]}
      numeric
      options={LIMITS.map((limit) => ({
        value: String(limit),
        label: limit === 0 ? t(`${name}.none`) : bytes(limit * MB),
      }))}
    />
  );
}

function Cache() {
  const { t, bytes } = useText();
  const [info, setInfo] = useState<CacheInfo | null>(null);
  const [unavailable, setUnavailable] = useState<string | false>(false);
  const [clearing, setClearing] = useState(false);
  const [cleared, setCleared] = useState(false);
  useEffect(() => {
    let gone = false;
    call("media.cacheInfo").then(
      (read) => gone || setInfo(read),
      (error) => {
        const code = error instanceof HostError ? error.info.code : "internal";
        if (!gone) setUnavailable(`error.${code}`);
      },
    );
    return () => {
      gone = true;
    };
  }, []);

  const name = "settings.preview.cache";
  const clear = async () => {
    setClearing(true);
    try {
      const left = await call("media.clearCache");
      const size = bytes(Math.max((info?.bytes ?? 0) - left.bytes, 0));
      setCleared(true);
      setInfo(left);
      showNotice({ kind: "success", text: `${name}.cleared`, values: { size } });
    } catch (error) {
      showError(error, `${name}.failed`);
      // Some of it may be gone.
      await call("media.cacheInfo").then(setInfo, () => undefined);
    }
    setClearing(false);
  };
  const usage =
    info && t(`${name}.usage`, { used: bytes(info.bytes), limit: bytes(info.limitBytes) });
  return (
    <SettingRow
      name={name}
      beside={usage}
      height={59}
      disabled={Boolean(unavailable)}
      note={
        <span className={own.bar} data-clearing={cleared || undefined}>
          <span style={{ scale: `${info ? Math.min(info.bytes / info.limitBytes, 1) : 0} 1` }} />
        </span>
      }
    >
      <Button
        busy={clearing || (!info && !unavailable)}
        disabled={Boolean(unavailable) || info?.bytes === 0}
        reason={t(unavailable || "settings.unavailable.cacheEmpty")}
        onClick={() => void clear()}
      >
        {t(`${name}.clear`)}
      </Button>
    </SettingRow>
  );
}
