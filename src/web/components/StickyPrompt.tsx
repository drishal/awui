// A slim bar over the top of the conversation naming the prompt of the turn being read, once that
// prompt has scrolled out of view while its answer has not. Click it to glide back to the prompt.
// It overlays the scroll area (no layout shift), and shares Conversation's batched turn geometry.
import { promptPreview } from "../delegate-report.js";
import type { Turn } from "../turns.js";
import { stickyLabel, stickyLine } from "../sticky-prompt.js";
import { scrollTurnIntoView } from "./scroll-into-turn.js";

/** `turnId` is null when no prompt belongs in the bar. `onBeforeGo`: the view is about to leave the end of the chat. */
export function StickyPrompt({ turnId, turns, scroller, hidden, onBeforeGo }: { turnId: string | null; turns: Turn[]; scroller: React.RefObject<HTMLDivElement | null>; hidden: boolean; onBeforeGo: () => void }) {
  const prompted = turns.filter((t) => t.prompt !== null);
  const index = prompted.findIndex((turn) => turn.id === turnId);
  const turn = prompted[index];
  if (hidden || !turn?.prompt) return null;
  const line = stickyLine(promptPreview(turn.prompt));
  return (
    <button
      type="button"
      className="sticky-prompt"
      aria-label={stickyLabel(index + 1, line)}
      onClick={() => {
        onBeforeGo();
        const reduced = window.matchMedia?.("(prefers-reduced-motion: reduce)").matches ?? false;
        const node = document.getElementById(`turn-${turn.id}`);
        if (node && scroller.current) scrollTurnIntoView(scroller.current, node, reduced ? "auto" : "smooth");
      }}
    >
      <span className="sticky-number" aria-hidden="true">
        #{index + 1}
      </span>
      <span className="sticky-text" aria-hidden="true">
        {line}
      </span>
    </button>
  );
}
