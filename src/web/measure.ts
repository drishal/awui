// Placement boxes, read for the geometry a control keeps rather than the one it is painting.
//
// A pressed or just-released control is drawn scaled (the family's give: `--pill-press`, motion.css) while its
// layout box never moves. `getBoundingClientRect` reports the painted box, and the release spring runs for
// --dur-spring (0.38 s), so anything that places itself against a control — a popover, a sliding face, a
// morphing card — can measure it a few percent off if it reads during that spring.
//
// `boxOf` takes the control's own give back out. A transform from an ancestor (a dialog mid-morph) stays in
// both boxes, so two boxes read this way are still comparable; only the element's own scale is undone, and
// only a scale about its centre (what a press does) has to be.

/** A box in the viewport's coordinates, in layout pixels. */
export type Box = { left: number; top: number; width: number; height: number };

/** The scale a computed `transform` still applies: 1 when there is none, or it is not a scale. */
export function scaleOf(transform: string): { x: number; y: number } {
  if (transform === "" || transform === "none") return { x: 1, y: 1 };
  const open = transform.indexOf("(");
  const numbers = transform
    .slice(open + 1, transform.lastIndexOf(")"))
    .split(",")
    .map((part) => Number.parseFloat(part));
  // matrix(a, b, c, d, e, f) and matrix3d()'s first two diagonal entries are the scales.
  const [x, y] = transform.startsWith("matrix3d") ? [numbers[0], numbers[5]] : [numbers[0], numbers[3]];
  return x && y && Number.isFinite(x) && Number.isFinite(y) ? { x, y } : { x: 1, y: 1 };
}

/** A box with its own centre-origin scale undone: a press give never moves the layout box it is drawn over. */
export function unscaled(box: Box, scale: { x: number; y: number }): Box {
  if (scale.x === 1 && scale.y === 1) return box;
  const width = box.width / scale.x;
  const height = box.height / scale.y;
  return { left: box.left + (box.width - width) / 2, top: box.top + (box.height - height) / 2, width, height };
}

/** A control's placement box: its rect with whatever press give it is painting taken out. */
export function boxOf(el: Element): DOMRect {
  const rect = el.getBoundingClientRect();
  const box = unscaled({ left: rect.left, top: rect.top, width: rect.width, height: rect.height }, scaleOf(getComputedStyle(el).transform));
  return new DOMRect(box.left, box.top, box.width, box.height);
}
