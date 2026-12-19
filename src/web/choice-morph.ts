// The selected model and effort's small piece moves from its chosen row into the chip that now
// names it. `handoff` carries bounds, not a second accessible control. `landTitle` applies the
// existing 240 ms first-line landing (or the small eased settle if the destination is far above).
// Keys name the exact ID the harness accepted, never a coincidentally similar label.
import { useLayoutEffect, type RefObject } from "react";
import { firstLineBox, handoff, landTitle, motionOff } from "./morph.js";

export function rememberChoice(id: string, element: HTMLElement | null): void {
  const source = firstLineBox(element);
  if (source && !motionOff()) handoff(`choice:${id}`, source);
}

export function useChoiceLanding(id: string | null, current: RefObject<HTMLElement | null>): void {
  useLayoutEffect(() => {
    if (id && current.current) landTitle(`choice:${id}`, current.current);
  }, [id]);
}
