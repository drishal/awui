// Layout heights include the grip and padding. Transformed screen rectangles would
// apply the opening dialog's scale a second time.
export function sheetFrames(direction: "push" | "back", from: number, to: number) {
  const push = direction === "push";
  return {
    height: from === to ? null : [{ height: `${from}px` }, { height: `${to}px` }],
    preview: push
      ? [{ transform: "translateY(0)", opacity: 1 }, { transform: "translateY(-12px)", opacity: 0.65, offset: 0.8 }, { transform: "translateY(-12px)", opacity: 0 }]
      : [{ transform: "translateY(0)", opacity: 1 }, { transform: "translateY(-8px)", opacity: 0 }],
    enter: [{ transform: `translateY(${push ? 8 : -12}px)`, opacity: push ? 0.72 : 0.65 }, { transform: "translateY(0)", opacity: 1 }],
  };
}
