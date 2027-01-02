// Model, agent, effort, and permission popovers use a measured glide. Pure
// geometry and one small hook translate the whole surface toward its trigger's
// facing edge, with a short opacity ramp whose rest frame stays fully opaque
// (menus keep full legibility over the hero; the ramp only marks the change).
import { useLayoutEffect, type RefObject } from "react";
import { motionOff } from "./morph.js";
import { boxOf } from "./measure.js";

/** A choice surface opens quickly and closes a little more quickly; neither springs the labels. */
export const POPUP_ENTER_MS = 190;
export const POPUP_LEAVE_MS = 140;
export const MORPH_TRAVEL_PX = 8;
/** The parts of a dialog that scroll on their own, over a bar that stays: a menu fits inside their visible box. */
const PANES = ".settings-pane, .worker-plan-editor > form";
export interface Box { top: number; left: number; right: number; bottom: number }


/** A glide from a sibling menu is a touch longer than a plain open: it travels and resizes. */
export const POPUP_GLIDE_MS = 260;
/** A menu closed this recently, in the same composer card, hands its place to the next one. */
const GLIDE_WINDOW_MS = 320;
let lastClosed: { card: Element; at: number; left: number; bottom: number; width: number; height: number } | null = null;

/** Remember where a composer menu stood as it began to close. */
function rememberClosed(chip: HTMLElement, box: DOMRect): void {
  const card = chip.closest(".composer-card");
  lastClosed = card ? { card, at: performance.now(), left: box.left, bottom: box.bottom, width: box.width, height: box.height } : null;
}

/** The first frame of a menu opening right after another one in the same card closed: the new panel at the old one's
 *  corner. Never cropped: its text stays whole all the way. Null when there is nothing to glide from (the record is used once). */
function takeGlideFrom(chip: HTMLElement, panel: DOMRect): Keyframe | null {
  const old = lastClosed;
  lastClosed = null;
  const card = chip.closest(".composer-card");
  if (!old || !card || old.card !== card || performance.now() - old.at > GLIDE_WINDOW_MS) return null;
  // Menus open above their chips, so the bottom-left corners line up.
  return { transform: `translate(${Math.round(old.left - panel.left)}px, ${Math.round(old.bottom - panel.bottom)}px)`, opacity: "0.6" };
}

/** The nearest ancestor between the chip and its owner whose box cuts its content off: a scrolling pane, a
 *  clipping panel. Null when everything between them is visible, so the owner's own box is the edge. */
function clipAbove(chip: HTMLElement, owner: HTMLElement | null): HTMLElement | null {
  for (let el = chip.parentElement; el && el !== owner; el = el.parentElement) {
    const style = getComputedStyle(el);
    if (style.overflowX !== "visible" || style.overflowY !== "visible") return el;
  }
  return null;
}

/** How far a clipping pane fades its content out at the far edge, read from the pane's own token (styles/settings.css):
 *  the placement must end a menu above that fade, not inside it. Zero for a clip that does not fade, and for a pane
 *  whose mask an open menu turned off, since a fade that is not drawn takes no room. */
function paneFade(clip: HTMLElement): number {
  const style = getComputedStyle(clip);
  if (style.maskImage === "none") return 0;
  const fade = Number.parseFloat(style.getPropertyValue("--pane-fade"));
  return Number.isFinite(fade) ? fade : 0;
}

/** A short, measured travel in the trigger's direction. A panel anchored below
 * rises; one above settles down. A wholly side-adjacent trigger gives horizontal
 * travel. With an overlapping trigger there is no invented corner or direction. */
export function morphShift(chip: Box, panel: Box): { x: number; y: number } {
  const above = chip.bottom <= panel.top;
  const below = chip.top >= panel.bottom;
  const left = chip.right <= panel.left;
  const right = chip.left >= panel.right;
  const inRow = chip.left < panel.right && chip.right > panel.left;
  const inColumn = chip.top < panel.bottom && chip.bottom > panel.top;
  if (inRow && inColumn) return { x: 0, y: 0 };
  if (left && !above && !below || right && !above && !below) return inColumn ? { x: left ? MORPH_TRAVEL_PX : -MORPH_TRAVEL_PX, y: 0 } : { x: 0, y: 0 };
  if ((above || below) && inRow) return { x: 0, y: above ? -MORPH_TRAVEL_PX : MORPH_TRAVEL_PX };
  let dx = 0;
  let dy = 0;
  if (left) dx = panel.left - chip.right;
  else if (right) dx = chip.left - panel.right;
  if (above) dy = panel.top - chip.bottom;
  else if (below) dy = chip.top - panel.bottom;
  if (dx > 0 && (dy === 0 || dx < dy)) return { x: left ? MORPH_TRAVEL_PX : -MORPH_TRAVEL_PX, y: 0 };
  if (dy > 0) return { x: 0, y: above ? -MORPH_TRAVEL_PX : MORPH_TRAVEL_PX };
  return { x: 0, y: 0 };
}

/** Open and close along the same facing edge. The entire panel, its heading,
 * choices and selection check remain laid out at full size throughout the glide;
 * none is bisected by an animated crop. Motion off does no WAAPI work. `visible`
 * stays true during the owner's leave, so reopening cancels a glide without a jump.
 *
 * `ownPlacement` is for a panel that already owns its edges (the context ring's usage popover hangs off
 * its own chip and measures its own room): it borrows the glide alone, and this hook never moves it. */
export function usePopupMorph(trigger: RefObject<HTMLElement | null>, panel: RefObject<HTMLElement | null>, visible: boolean, leaving: boolean, local = false, ownPlacement = false): void {
  useLayoutEffect(() => {
    if (!visible) return;
    const face = panel.current;
    const chip = trigger.current;
    if (!face || !chip) return;
    // Locally anchored model and effort panels share the motion below but never inherit
    // the composer card's coordinates as their catalogue or slider changes size.
    const measure = () => {
      if (getComputedStyle(face).position === "fixed") return;
      const chipRect = boxOf(chip);
      const card = chip.closest<HTMLElement>(".composer");
      if (local || !card || chip.closest(".dialog-body")) {
        const owner = chip.closest<HTMLElement>(".dialog-body, .composer-card");
        const dialog = owner?.classList.contains("dialog-body") === true;
        // What clips the menu is not always the box it sits in: Settings scrolls, and fades its last rows, inside
        // .settings-pane, so a field low in a long section is cut there long before the dialog body ends. The
        // dialog body (or the composer card) stays the visible owner: the catalogue must never turn a settings
        // sheet sideways to reach a still-viewport-contained outlying popup.
        const clip = clipAbove(chip, owner);
        const bounds = (clip ?? owner)?.getBoundingClientRect() ?? null;
        const inset = dialog ? 18 : 12;
        // The stylesheet caps a form's menu at min(360px, 80vw); an inline width only ever fits it to less room
        // than that, so the Selects in Dashboard, RoomEditor and BotEditor keep the cap they were drawn with.
        const cap = Math.min(360, window.innerWidth * 0.8);
        const room = bounds ? bounds.width - inset * 2 : cap;
        face.style.maxWidth = room < cap ? `${Math.max(120, room)}px` : "";
        const width = face.getBoundingClientRect().width;
        const first = bounds ? bounds.left + inset : 8;
        const last = bounds ? bounds.right - inset : window.innerWidth - 8;
        const left = Math.max(first, Math.min(last - width, chipRect.left - 4));
        face.style.left = `${Math.round(left - chipRect.left)}px`;
        if (dialog) {
          // Permission can rise over the title grip/Close in a short sheet. Prefer below
          // when it fits; otherwise clamp to visible body content without hiding a header.
          const body = owner!.getBoundingClientRect();
          const header = owner!.querySelector<HTMLElement>(".dialog-head");
          const height = face.getBoundingClientRect().height;
          const headerBottom = header ? header.getBoundingClientRect().bottom : body.top + 18;
          // The parent edge does not settle usability: a top-clamped menu must also leave
          // the dialog's title and Close glyph visibly and interactively available.
          const floor = headerBottom + 8;
          // A scrolling pane fades its last rows, so the menu must end above that fade as well as the bar.
          const ceiling = (bounds?.bottom ?? body.bottom) - inset - (clip ? paneFade(clip) : 0);
          // A form's select drops under its field wherever it fits, as it does outside a dialog; over it, it hides its own label.
          const field = chip.closest(".select-wrap") !== null;
          if (chip.closest(PANES)) {
            // Settings scrolls a section inside its own pane (the worker plan does too), and the Save bar sits right under it: the menu has to
            // fit that visible box, never hang off the chip into the pane's overflow. The side of the chip with more
            // room takes it, and a catalogue taller than that room scrolls its own list. Both edges hold, so a pane
            // scrolled under an open menu cannot cut its last row, and the menu keeps a gutter off the pane's edge.
            const head = Math.max(floor, (bounds?.top ?? floor) + 8);
            const aboveRoom = chipRect.top - 8 - head;
            const belowRoom = ceiling - chipRect.bottom - 8;
            // The model picker's own search, filters and foot take 200px, so beside a chip mid-pane its list was a sliver:
            // it keeps room for three rows and covers the chip instead.
            const room = Math.max(aboveRoom, belowRoom, face.classList.contains("model-pop") ? 320 : 0);
            face.style.maxHeight = `${Math.max(120, Math.min(room, ceiling - head))}px`;
            const fit = face.offsetHeight;
            const wanted = !(field && fit <= belowRoom) && aboveRoom >= belowRoom ? chipRect.top - 8 - fit : chipRect.bottom + 8;
            const top = Math.min(Math.max(head, wanted), Math.max(head, ceiling - fit));
            face.style.bottom = "auto";
            face.style.top = `${Math.round(top - chipRect.top)}px`;
          } else {
            const above = chipRect.top - height - 8;
            const below = chipRect.bottom + 8;
            face.style.maxHeight = `${Math.max(120, ceiling - floor)}px`;
            const availableHeight = face.offsetHeight;
            const top = (field || above < floor) && below + availableHeight <= ceiling ? below : Math.max(floor, above);
            face.style.bottom = "auto";
            face.style.top = `${Math.round(top - chipRect.top)}px`;
          }
        }
        return;
      }
      const owner = face.offsetParent instanceof HTMLElement ? face.offsetParent : null;
      const socket = face.getBoundingClientRect();
      const origin = owner?.getBoundingClientRect();
      if (!origin) return;
      const left = Math.max(8, Math.min(window.innerWidth - 8 - socket.width, chipRect.left));
      const visibleCard = chip.closest<HTMLElement>(".composer-card") ?? card;
      const cardRect = visibleCard.getBoundingClientRect();
      // Eight pixels from the visible card, not from the composer's wider box (whose padding added a hidden 12).
      const belowEdge = Math.max(chipRect.bottom, cardRect.bottom) + 8;
      const below = window.innerHeight - belowEdge >= socket.height + 8;
      const top = below
        ? belowEdge
        : Math.max(8, cardRect.top - socket.height - 8);
      face.style.left = `${Math.round(left - origin.left)}px`;
      face.style.bottom = "auto";
      face.style.top = `${Math.round(top - origin.top)}px`;
    };
    // A Settings section scrolls under an open menu, and that pane's visible box is the menu's only room: the fit is
    // measured again on each scroll, so the pane's edge never cuts the last row.
    const pane = chip.closest<HTMLElement>(PANES);
    // Content arriving late can change a card-anchored panel's height and chosen side.
    const grow = new ResizeObserver(() => measure());
    const watch = () => {
      if (ownPlacement) return;
      measure();
      grow.observe(face);
      window.addEventListener("resize", measure);
      pane?.addEventListener("scroll", measure, { passive: true });
    };
    watch();
    const unwatch = () => {
      grow.disconnect();
      window.removeEventListener("resize", measure);
      pane?.removeEventListener("scroll", measure);
    };
    if (motionOff() || typeof face.animate !== "function") {
      delete face.dataset.morph;
      return unwatch;
    }
    // Do not start the clock while placement and styles are still changing. On reopen,
    // retain the position already visible under the leave rather than snapping back to rest.
    const openingRun = face.getAnimations().find(animation => animation.id === "morph:popup");
    openingRun?.pause();
    const a = face.getBoundingClientRect();
    const b = boxOf(chip);
    const shift = morphShift({ top: b.top - a.top, left: b.left - a.left, right: b.right - a.left, bottom: b.bottom - a.top }, { top: 0, left: 0, right: a.width, bottom: a.height });
    const facing = `translate(${shift.x}px, ${shift.y}px)`;
    const current = getComputedStyle(face);
    const currentTransform = current.transform;
    const currentOpacity = current.opacity;
    // A phone's sheet is fixed to the screen's edge: it keeps its own rise and leave, and hands nothing to a sibling.
    const fixed = getComputedStyle(face).position === "fixed";
    // Another composer menu closed a moment ago: this one grows out of where that one stood (its corner, then its size),
    // so choosing between the chips reads as one surface changing, not one menu vanishing and another appearing.
    const from0 = openingRun || leaving || fixed ? null : takeGlideFrom(chip, a);
    const from = { transform: currentTransform === "none" ? "translate(0, 0)" : currentTransform, opacity: currentOpacity };
    // Opening drifts in from the chip's side and a little faint; a leave is that in reverse, back toward the chip and out,
    // monotonically, never holding for two frames before it goes. The text is never cropped on the way.
    const away = leaving ? from : from0 ?? { transform: facing, opacity: "0.96" };
    const rest = leaving ? { transform: facing, opacity: "0" } : { transform: "translate(0, 0)", opacity: "1" };
    if (leaving && !fixed) rememberClosed(chip, a);
    // WAAPI owns the initial offset from frame zero; an inline transform above the newer
    // animation would override it and can look like a first-frame snap on a fast refresh.
    face.style.transform = "none";
    face.style.opacity = from.opacity;
    const previousCompositing = face.style.willChange;
    face.style.willChange = "transform, opacity";
    face.dataset.morph = leaving ? "leaving" : "";
    // Said for a panel with an arrival of its own (model-pour.ts): this one is already arriving from its neighbour.
    if (from0) face.dataset.glide = "";
    else delete face.dataset.glide;
    const run = face.animate([away, rest], {
      id: "morph:popup",
      duration: leaving ? POPUP_LEAVE_MS : from0 ? POPUP_GLIDE_MS : POPUP_ENTER_MS,
      easing: "cubic-bezier(.2, 0, 0, 1)",
    });

    void run.finished.then(() => {
      face.style.transform = "";
      // A leave stays invisible until useLeave unmounts it; clearing the inline style here
      // would paint the base panel at opacity 1 for the rest of the unmount window.
      face.style.opacity = leaving ? "0" : "";
      if (!face.getAnimations().some(animation => animation.id === "morph:popup")) face.style.willChange = previousCompositing;
    }, () => {
      // A cancelled morph (a reopen) also releases its compositing intent and
      // its inline displacement, or the next owned animation starts from a ghost.
      face.style.transform = "";
      face.style.opacity = "";
      face.style.willChange = previousCompositing;
    });
    return () => {
      unwatch();
      run.cancel();
    };
  }, [visible, leaving, trigger, panel, local, ownPlacement]);
}
