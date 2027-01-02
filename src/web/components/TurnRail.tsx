// A thin rail of per-turn marks for long chats (after DeepSeek Harness's turn
// navigator). Desktop only; hidden by CSS on narrow screens and for short chats.
// It draws the current turn that turn-spy.ts reads for the chapters card too, so one
// scroll answer names the same chapter in both places.
import { promptPreview } from "../delegate-report.js";
import type { Turn } from "../turns.js";
import { scrollTurnIntoView } from "./scroll-into-turn.js";
import { MIN_PROMPTS } from "../turn-spy.js";

/** `onReveal`: the turn is not drawn yet (a long chat draws its older turns after its end). */
export function TurnRail({ turns, active, scroller, onReveal, onBeforeGo }: { turns: Turn[]; active: string | null; scroller: React.RefObject<HTMLDivElement | null>; onReveal: (id: string) => void; onBeforeGo: () => void }) {
  const prompted = turns.filter((t) => t.prompt !== null);
  if (prompted.length < MIN_PROMPTS) return null;
  return (
    <nav className="turn-rail" aria-label="Jump to turn">
      {prompted.map((turn, i) => {
        const preview = promptPreview(turn.prompt).replace(/\s+/g, " ").slice(0, 90);
        return (
          <button
            key={turn.id}
            type="button"
            className={`rail-mark${turn.id === active ? " is-active" : ""}${turn.live ? " is-live" : ""}`}
            aria-label={`Turn ${i + 1}: ${preview}`}
            aria-current={turn.id === active ? "true" : undefined}
            onClick={() => {
              onBeforeGo();
              const node = document.getElementById(`turn-${turn.id}`);
              if (node && scroller.current) scrollTurnIntoView(scroller.current, node, "smooth");
              else onReveal(turn.id);
            }}
          >
            <span className="rail-tick" aria-hidden="true" />
            <span className="rail-preview" aria-hidden="true">
              {preview}
            </span>
          </button>
        );
      })}
    </nav>
  );
}
