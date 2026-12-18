// The composer's focus pulse (polish item 3): when the composer card takes focus from outside
// itself — a click, Tab, or the programmatic focus a link or a handoff lands there — its ring
// expands and settles back once (motion.css's composer-focus-pulse on --spring). One hook shared
// by the chat composer and the start screen's, so autofocus on the start screen pulses the same
// way. Only the card's ring moves: the class drives a box-shadow-spread animation, so the box,
// its children and the caret never reflow. Armed only when the box takes focus from outside the
// card: a keystroke never changes focus, and a menu the composer opened returns focus to a chip
// inside the card, so neither pulses again. Reduced motion (the token rule) or Simple bars
// (capillary.ts's liquidEffects off) never runs the animation; the state clears on outside blur
// and on animation end, so it cannot stick.
import { useCallback, useLayoutEffect, useRef, useState } from "react";
import { fluidEffectsOn } from "./capillary.js";

export function useFocusPulse(card: React.RefObject<HTMLElement | null>): {
  pulsing: boolean;
  onFocus: (e: React.FocusEvent<HTMLElement>) => void;
  onBlur: (e: React.FocusEvent<HTMLElement>) => void;
} {
  const [pulsing, setPulsing] = useState(false);
  // The queued arm's rAF id: cancelled on a re-arm and on unmount, so a re-render or a cancelled
  // animation cannot leave the class stuck on the card.
  const frame = useRef(0);

  useLayoutEffect(() => () => cancelAnimationFrame(frame.current), []);

  const onFocus = useCallback((e: React.FocusEvent<HTMLElement>) => {
    if (!(e.target as HTMLElement).closest(".composer-input")) return;
    if (e.relatedTarget instanceof Node && e.currentTarget.contains(e.relatedTarget)) return;
    // Reduced motion (the token rule) or Simple bars: no animation will run, so no class either.
    if (window.matchMedia("(prefers-reduced-motion: reduce)").matches) return;
    if (!fluidEffectsOn()) return;
    setPulsing(false);
    cancelAnimationFrame(frame.current);
    frame.current = requestAnimationFrame(() => setPulsing(true));
  }, []);

  const onBlur = useCallback((e: React.FocusEvent<HTMLElement>) => {
    if (e.relatedTarget instanceof Node && e.currentTarget.contains(e.relatedTarget)) return;
    cancelAnimationFrame(frame.current);
    setPulsing(false);
  }, []);

  // React has no animationcancel prop. Listen for both outcomes on this card alone.
  useLayoutEffect(() => {
    const node = card.current;
    if (!node || !pulsing) return;
    const finish = (e: AnimationEvent) => {
      if (e.target === node && e.animationName === "composer-focus-pulse") setPulsing(false);
    };
    node.addEventListener("animationend", finish);
    node.addEventListener("animationcancel", finish);
    return () => {
      node.removeEventListener("animationend", finish);
      node.removeEventListener("animationcancel", finish);
    };
  }, [card, pulsing]);

  return { pulsing, onFocus, onBlur };
}
