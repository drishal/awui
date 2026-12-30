// The icon button that reads one figure again (the Git row's status, the context usage). It says it is working:
// the glyph is the spinner until the answer is in, and a second press waits for it.
import { useState } from "react";
import { IconRefresh, Spinner } from "../icons.js";

export function RefreshButton({ onRefresh, size = 15, label = "Refresh" }: { onRefresh: () => Promise<void>; size?: number; label?: string }) {
  const [refreshing, setRefreshing] = useState(false);
  return (
    <button
      type="button"
      className="icon-btn"
      aria-label={label}
      title={label}
      disabled={refreshing}
      onClick={() => {
        setRefreshing(true);
        void onRefresh().finally(() => setRefreshing(false));
      }}
    >
      {refreshing ? <Spinner size={size - 1} /> : <IconRefresh size={size} />}
    </button>
  );
}
