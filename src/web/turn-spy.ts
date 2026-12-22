// Which prompt turn the transcript's viewport is showing: one scroll listener and one geometry batch.
// The tick rail, sticky prompt and chapters card share it, rather than laying out every turn per frame.
import { stickyTurn } from "./sticky-prompt.js";

/** Short chats have no chapter UI: three prompts is the threshold the list and the rail share. */
export const MIN_PROMPTS = 3;
const READ_OFFSET = 80;

export interface TurnReading {
  chapter: string | null;
  sticky: string | null;
}
export interface TurnBound {
  top: number;
  bottom: number;
  promptBottom: number;
}

/** Both decisions are a binary search over cached ordered bounds. Scrolling alone reads no rects. */
export function turnReading(bounds: readonly TurnBound[], ids: readonly string[], scrollTop: number): TurnReading {
  let low = 0;
  let high = bounds.length - 1;
  let current = -1;
  while (low <= high) {
    const mid = (low + high) >> 1;
    if ((bounds[mid] as TurnBound).top <= scrollTop + READ_OFFSET) { current = mid; low = mid + 1; } else high = mid - 1;
  }
  const stickyIndex = stickyTurn(bounds.length, (index) => {
    const bound = bounds[index] as TurnBound;
    return { promptBottom: bound.promptBottom - scrollTop, bottom: bound.bottom - scrollTop };
  });
  return { chapter: bounds[current] ? ids[current] ?? null : ids[0] ?? null, sticky: bounds[stickyIndex] ? ids[stickyIndex] ?? null : null };
}

/** Return whether an update would change a consumer; avoid re-rendering for the same turn. */
export function sameTurnReading(a: TurnReading, b: TurnReading): boolean {
  return a.chapter === b.chapter && a.sticky === b.sticky;
}

/** A frame-batched geometry read and one scroll listener. The thread-size observer requests a read only
 * when a reply, an older-turn batch or a viewport resize can have changed actual layout bounds. */
export function watchTurns(scroller: HTMLDivElement | null, ids: readonly string[], update: (reading: TurnReading) => void): () => void {
  let frame = 0;
  if (!scroller) return () => {};
  let bounds: TurnBound[] = [];
  const measure = () => {
    bounds = [];
    const firstMissing = ids.findIndex((id) => document.getElementById(`turn-${id}`) === null);
    const top = scroller.getBoundingClientRect().top;
    for (const id of firstMissing < 0 ? ids : ids.slice(0, firstMissing)) {
      const node = document.getElementById(`turn-${id}`) as HTMLElement;
      const prompt = node.querySelector<HTMLElement>(".turn-prompt");
      if (!prompt) continue;
      const box = node.getBoundingClientRect();
      const promptBox = prompt.getBoundingClientRect();
      bounds.push({ top: box.top - top + scroller.scrollTop, bottom: box.bottom - top + scroller.scrollTop, promptBottom: promptBox.bottom - top + scroller.scrollTop });
    }
  };
  const request = () => {
    if (frame) return;
    frame = requestAnimationFrame(() => {
      frame = 0;
      update(turnReading(bounds, ids, scroller.scrollTop));
    });
  };
  // Measured inside the observer: the browser has just laid the page out, so these reads cost no layout of their
  // own (a frame later, a streamed word would have dirtied it again). It also reports once on observe, the first read.
  const observer = new ResizeObserver(() => { measure(); request(); });
  observer.observe(scroller);
  if (scroller.firstElementChild) observer.observe(scroller.firstElementChild);
  scroller.addEventListener("scroll", request, { passive: true });
  return () => {
    if (frame) cancelAnimationFrame(frame);
    observer.disconnect();
    scroller.removeEventListener("scroll", request);
  };
}
