// Layout heights include the grip and padding. Transformed screen rectangles would
// apply the opening dialog's scale a second time.
export function sheetFrames(direction: "push" | "back", from: number, to: number, start = { transform: "none", opacity: 1 }) {
  const push = direction === "push";
  return {
    height: from === to ? null : [{ height: `${from}px` }, { height: `${to}px` }],
    preview: [
      start,
      { transform: `translateY(${push ? -12 : -8}px)`, opacity: Math.min(start.opacity, 0.65), offset: 0.8 },
      { transform: `translateY(${push ? -12 : -8}px)`, opacity: 0 },
    ],
    enter: [{ transform: `translateY(${push ? 8 : -12}px)`, opacity: push ? 0.72 : 0.65 }, { transform: "translateY(0)", opacity: 1 }],
  };
}
