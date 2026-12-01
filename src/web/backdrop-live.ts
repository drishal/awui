// Whether a frosted surface may keep its blur right now, as one attribute on <html> that the menu faces read
// (glass.css). A backdrop blur under a page that is changing is re-rendered on every frame, so while the visible
// thread streams, a session works, or anything scrolls, the menus wear their solid face instead. The attribute
// goes on at once and comes off only after a settle pause: a run's chunks arrive many times a second and a scroll
// ends in a burst of events, so clearing it immediately would flicker a menu between two faces.
//
// Nothing here reads layout: the sources are pieces of app state a component already has, and the scroll
// listener is passive and capture-only (it must hear a scroller's own scroll, not only the page's).
const ATTRIBUTE = "data-backdrop-live";

/** How long the solid face outlives the last thing that moved. */
export const SETTLE_MS = 600;

/** The sources that are on right now, by name: the visible thread, the sessions that are working. */
const on = new Set<string>();
let settle: ReturnType<typeof setTimeout> | null = null;

const paint = (live: boolean): void => {
  document.documentElement.toggleAttribute(ATTRIBUTE, live);
};

/** Give the blur back after SETTLE_MS, unless something turned on again in the meantime. */
const settleSoon = (): void => {
  if (settle !== null) clearTimeout(settle);
  settle = setTimeout(() => {
    settle = null;
    if (on.size === 0) paint(false);
  }, SETTLE_MS);
};

/**
 * One named reason to drop the blur — a streaming thread, a running session. The attribute stays while any
 * source is on; turning the last one off starts the settle pause instead of clearing at once.
 */
export function setBackdropSource(name: string, live: boolean): void {
  if (live) {
    on.add(name);
    if (settle !== null) {
      clearTimeout(settle);
      settle = null;
    }
    paint(true);
    return;
  }
  on.delete(name);
  if (on.size === 0) settleSoon();
}

/** Something moved (the one document scroll listener): drop the blur now and keep it dropped for a moment. */
export function pulseBackdrop(): void {
  paint(true);
  if (on.size === 0) settleSoon();
}
