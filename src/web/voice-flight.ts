// The drop dictation travels in: from the microphone up into the status island, and out of it again when it ends
// (StatusIsland.tsx says when). It is drawn over the page and holds nothing, so a flight that is cut short loses nothing.
//
// It is one curve sampled into keyframes rather than an easing on a straight line, because what makes it read as liquid
// is that it leaves upward, bends, and is stretched along its way as much as it is fast.
import { motionOff } from "./morph.js";

type Spot = Pick<DOMRect, "left" | "top" | "width" | "height">;
export interface DropFrame { x: number; y: number; /** Which way it is heading, in radians. */ turn: number; /** Along its way and across it. */ long: number; thin: number }

const FRAMES = 22;
const middle = (spot: Spot) => ({ x: spot.left + spot.width / 2, y: spot.top + spot.height / 2 });

/** The drop's way: rising it goes up first and bends into the island's end, and falling is the same way back. */
export function dropFrames(from: Spot, to: Spot, way: "rise" | "fall"): DropFrame[] {
  const [a, b] = [middle(from), middle(to)];
  const bend = way === "rise" ? { x: a.x, y: b.y } : { x: b.x, y: a.y };
  return Array.from({ length: FRAMES + 1 }, (_, i) => {
    const time = i / FRAMES;
    // It hangs on to where it leaves, and is still moving as it arrives: something catches it there.
    const at = time * time * (2.2 - 1.2 * time);
    const speed = (4.4 * time - 3.6 * time * time) / 1.34;
    const [p, q] = [1 - at, at];
    const [dx, dy] = [2 * p * (bend.x - a.x) + 2 * q * (b.x - bend.x), 2 * p * (bend.y - a.y) + 2 * q * (b.y - bend.y)];
    return {
      x: p * p * a.x + 2 * p * q * bend.x + q * q * b.x,
      y: p * p * a.y + 2 * p * q * bend.y + q * q * b.y,
      turn: Math.atan2(dy, dx),
      long: 1 + 0.75 * speed,
      thin: 1 - 0.3 * speed,
    };
  });
}

const FLIGHT_MS = 320;
/** The drop and the tail it draws out: beads close enough behind each other to stay one body at full speed. */
const BEADS = Array.from({ length: 10 }, (_, i) => ({ late: i * 5, size: 1 - 0.075 * i }));

/** Where the caret stands in a prompt: the chat's editor says so itself, a textarea has to be copied to find out. */
export function caretSpot(area: HTMLElement): Spot {
  if (!(area instanceof HTMLTextAreaElement)) {
    const picked = document.getSelection();
    const range = picked?.rangeCount && area.contains(picked.focusNode) ? picked.getRangeAt(0).cloneRange() : null;
    range?.collapse(false);
    const at = range?.getClientRects()[0];
    const box = area.getBoundingClientRect();
    // Scrolled out of sight, it is the nearest edge the drop lands on.
    return at ? { left: at.left, top: Math.min(box.bottom - at.height, Math.max(box.top, at.top)), width: 0, height: at.height } : { left: box.left + 24, top: box.top, width: 0, height: Math.min(box.height, 24) };
  }
  const [style, box, copy, caret] = [getComputedStyle(area), area.getBoundingClientRect(), document.createElement("div"), document.createElement("span")];
  for (const name of ["font", "letter-spacing", "line-height", "padding", "border", "box-sizing", "overflow-wrap", "word-break", "tab-size"]) copy.style.setProperty(name, style.getPropertyValue(name));
  Object.assign(copy.style, { position: "fixed", visibility: "hidden", whiteSpace: "pre-wrap", top: "0", left: "0", width: `${area.clientWidth}px` });
  caret.textContent = "\u200b";
  copy.append(area.value.slice(0, area.selectionEnd), caret);
  document.body.append(copy);
  const { offsetLeft: x, offsetTop: y, offsetHeight: tall } = caret;
  copy.remove();
  return { left: box.left + x, top: Math.min(box.bottom - tall, Math.max(box.top, box.top + y - area.scrollTop)), width: 0, height: tall };
}

/** Send a drop on its way. `landed` is called as it arrives; the answer takes it out of the air. Null when nothing may move. */
export function flyDrop(from: Spot, to: Spot, way: "rise" | "fall", landed?: () => void): (() => void) | null {
  if (motionOff() || document.hidden) return null;
  const frames = dropFrames(from, to, way);
  const flying = BEADS.map(({ late, size }) => {
    const bead = document.createElement("span");
    bead.className = "voice-drop";
    bead.setAttribute("aria-hidden", "true");
    document.body.append(bead);
    const flight = bead.animate(
      frames.map((f, i) => ({
        transform: `translate(${f.x}px, ${f.y}px) rotate(${f.turn}rad) scale(${f.long * size}, ${f.thin * size})`,
        opacity: i === 0 ? 0 : 1,
      })),
      { duration: FLIGHT_MS, delay: late, fill: "both" },
    );
    const gone = () => bead.remove();
    flight.finished.then(() => {
      if (late > 0 || way === "rise") return gone();
      // Falling, nothing catches it: it spreads on what it lands on.
      const end = frames.at(-1)!;
      const at = `translate(${end.x}px, ${end.y}px)`;
      bead.animate([{ transform: `${at} scale(1)`, opacity: 0.55 }, { transform: `${at} scale(4, 2.4)`, opacity: 0 }], { duration: FLIGHT_MS, easing: "ease-out", fill: "both" }).finished.then(gone, gone);
    }, gone);
    return flight;
  });
  flying[0]!.finished.then(() => landed?.(), () => {});
  return () => {
    for (const flight of flying) flight.cancel();
  };
}
