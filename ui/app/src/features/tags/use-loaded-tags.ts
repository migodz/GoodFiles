import { useCallback, useEffect, useState } from "react";
import { HostError } from "../../core/bridge";
import { loadTags, useTags } from "../../core/tags";

/** Reads the tags when nobody has done so before, and says why that is not possible. */
export function useLoadedTags(): { failed: string | null; load: () => void } {
  const [failed, setFailed] = useState<string | null>(null);
  const load = useCallback(() => {
    setFailed(null);
    loadTags().catch((error: unknown) =>
      setFailed(error instanceof HostError ? error.info.code : "internal"),
    );
  }, []);
  useEffect(() => {
    if (!useTags.getState().loaded) load();
  }, [load]);
  const loaded = useTags((state) => state.loaded);
  return { failed: loaded ? null : failed, load };
}
