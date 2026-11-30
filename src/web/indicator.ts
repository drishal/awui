// The geometry of a sliding face: the underline that glides to the active tab (session tabs), the pill that
// stretches to the chosen option (segmented pills and the Usage switch), and the fill that follows the open
// section down the settings rail. Pure so the maths is unit-tested; the component (SlidingIndicator.tsx) only
// measures, and reads a strip that runs across the page as readily as one that runs down it.
export interface IndicatorBox {
  /** Where the item starts along the strip, in viewport pixels. */
  offset: number;
  /** How long it is along the strip. */
  size: number;
}

/** Where the face sits: the active item's box against its strip, in the strip's own coordinates, rounded to
 * whole pixels so the edge stays sharp. */
export function indicatorRect(boxes: readonly IndicatorBox[], active: number, stripOffset: number): IndicatorBox | null {
  const box = boxes[active];
  if (!box || box.size <= 0) return null;
  return { offset: Math.round(box.offset - stripOffset), size: Math.round(Math.max(0, box.size)) };
}

/** The edge that leads the glide: the face stretches toward the new box by moving its two edges at slightly
 * different tempos (indicator.css), so the trailing edge lags a beat. Moving away from the strip's start leads
 * with that far edge, moving back with the near one. */
export function leadingEdge(from: IndicatorBox | null, to: IndicatorBox): "start" | "end" {
  if (from === null) return "start";
  const fromMid = from.offset + from.size / 2;
  const toMid = to.offset + to.size / 2;
  return toMid >= fromMid ? "end" : "start";
}

/**
 * The face's two insets along the strip: the room it leaves at the start edge and at the end edge. A face placed
 * by both edges stretches through any move, however the old and new boxes are sized — placing it by an offset and
 * a length only stretches when those two lengths differ, which equal rows never do.
 *
 * `stripSize` is the strip's visible length (clientWidth/clientHeight), and the rect is measured in content
 * coordinates. The end inset may be negative: an item past the visible end of a scrolling strip insets the face
 * from the strip's own right edge by a negative amount, and that is what keeps the face its item's width instead
 * of collapsing it to zero.
 */
export function edgeInsets(rect: IndicatorBox, stripSize: number): { start: number; end: number } {
  return { start: rect.offset, end: Math.round(stripSize - rect.offset - rect.size) };
}
