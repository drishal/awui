// Team's pinned-page list: a small metadata projection, refreshed on mount and
// after inverse writes, then at a short interval to show routine versions.
import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import type { PageOwner, PinnedPageView } from "../shared/protocol.js";
import { errorText } from "./api.js";
import { fetchPins } from "./page-actions.js";
import { startAlignedTimer } from "./aligned-clock.js";

export function usePinnedPages(given: PageOwner | null) {
  const generation = useRef(0);
  // Callers build the owner inline, so it is the pair that identifies it: a new object each render must not restart the list.
  const kind = given?.kind;
  const id = given?.id;
  const owner = useMemo<PageOwner | null>(() => (kind && id ? ({ kind, id } as PageOwner) : null), [kind, id]);
  const [pages, setPages] = useState<PinnedPageView[] | null>(null);
  const [error, setError] = useState<string | null>(null);
  const refresh = useCallback(async () => {
    const call = ++generation.current;
    if (!owner) { setPages(null); return; }
    try { const rows = await fetchPins(owner); if (call === generation.current) setPages(rows); setError(null); }
    catch (cause) { if (call === generation.current) setError(errorText(cause)); }
  }, [owner]);
  useEffect(() => {
    setPages(null);
    generation.current++;
    void refresh();
    // The pinned-page list is metadata, not a transcript: a room/bot routine's
    // new version becomes visible here without keeping a live agent stream.
    const stop = startAlignedTimer(() => void refresh(), 4000);
    return () => { generation.current++; stop(); };
  }, [refresh]);
  return { pages, error, refresh };
}
