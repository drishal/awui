// The terminal's colours as the app's theme gives them: the app's CSS variables on its root element, read as the CSS text they
// hold (a hex, an rgb(), a color-mix(): the surface parses whatever the browser can). One place, so the panel that sends
// them in its `start` message and the frame that reads them from its same-origin parent before that message arrives agree.
import type { SurfaceTheme } from "./surface.js";

/** The theme the variables on `root` describe; a field is "" when the variable is not set there. */
export function themeFromTokens(root: Element): SurfaceTheme {
  const styles = getComputedStyle(root);
  const read = (name: string) => styles.getPropertyValue(name).trim();
  return { background: read("--surface-2"), foreground: read("--text"), cursor: read("--accent"), cursorAccent: read("--surface-2"), selectionBackground: read("--selection") };
}

/** Whether every colour of a theme is there (a page with none of the app's variables gives empty ones). */
export function themeIsComplete(theme: SurfaceTheme): boolean {
  return Object.values(theme).every((value) => value !== "");
}
