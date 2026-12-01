// Which prompt turn the transcript's viewport is showing: one scroll listener, and both readers of
// it — the tick rail and the chapters card in the Active work panel — name the same chapter.
// Owned by Conversation because it owns the scroller; the rail and the panel only draw the answer.
import { useEffect, useState, type RefObject } from "react";

/** Short chats have no chapter UI: three prompts is the threshold the list and the rail share. */
export const MIN_PROMPTS = 3;
/** A turn counts as current once its top has crossed this much of the scroller's own top edge. */
const READ_OFFSET = 80;

/**
 * The id of the prompt turn at the top of the reading area, or null for a short chat.
 * `ids` is the prompted turns in transcript order; the effect keys on their text so a
 * streaming answer does not re-subscribe the listener on every chunk.
 */
export function useActiveTurn(scroller: RefObject<HTMLDivElement | null>, ids: readonly string[]): string | null {
  const [active, setActive] = useState<string | null>(null);
  const key = ids.join(",");
  useEffect(() => {
    const list = key ? key.split(",") : [];
    const el = scroller.current;
    if (!el || list.length < MIN_PROMPTS) return;
    let frame = 0;
    const update = () => {
      frame = 0;
      const top = el.getBoundingClientRect().top + READ_OFFSET;
      let current: string | null = null;
      for (const id of list) {
        const node = document.getElementById(`turn-${id}`);
        if (node && node.getBoundingClientRect().top <= top) current = id;
      }
      const next = current ?? list[0] ?? null;
      setActive((value) => (value === next ? value : next));
    };
    const onScroll = () => {
      if (!frame) frame = window.requestAnimationFrame(update);
    };
    update();
    el.addEventListener("scroll", onScroll, { passive: true });
    return () => {
      el.removeEventListener("scroll", onScroll);
      if (frame) window.cancelAnimationFrame(frame);
    };
  }, [scroller, key]);
  return ids.length < MIN_PROMPTS ? null : active;
}
