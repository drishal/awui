// Team's pinned-page list: a small metadata projection, refreshed on mount and
// after inverse writes, then at a short interval to show routine versions.
import { useCallback, useEffect, useRef, useState } from "react";
import type { PageOwner, PinnedPageView } from "../shared/protocol.js";
import { errorText } from "./api.js";
import { fetchPins } from "./page-actions.js";

export function usePinnedPages(owner: PageOwner | null) {
  const generation = useRef(0);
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
    const timer = setInterval(() => void refresh(), 4000);
    return () => { generation.current++; clearInterval(timer); };
  }, [refresh]);
  return { pages, error, refresh };
}
