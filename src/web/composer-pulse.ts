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

  // The CSSAnimation's finished promise is the outcome contract: fulfilment on its normal end,
  // rejection on cancel. Both are handled; a DOM animationcancel may never reach this element.
  useLayoutEffect(() => {
    if (!pulsing) return;
    // Capture on the commit that adds the class. A later frame can miss a pulse cancelled
    // between commit and paint, leaving no animation to clear the class.
    const pulse = card.current?.getAnimations().find((animation) => animation instanceof CSSAnimation && animation.animationName === "composer-focus-pulse");
    if (!pulse) {
      setPulsing(false);
      return;
    }
    let current = true;
    const finish = () => {
      if (current) setPulsing(false);
    };
    void pulse.finished.then(finish, finish);
    return () => { current = false; };
  }, [card, pulsing]);

  return { pulsing, onFocus, onBlur };
}
