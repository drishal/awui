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

/** The app's monospace stack (`--font-mono`: the bundled JetBrains Mono, a theme.yml `fonts.mono`, or the device's own fonts under
 *  Settings → Font = System), or "" when the root has none. The terminal draws with it, so it matches the rest of the app. */
export function monoFontFromTokens(root: Element): string {
  return getComputedStyle(root).getPropertyValue("--font-mono").trim();
}

/** The `@font-face` rules of a same-origin document's stylesheets. The terminal is its own document, so a face the app ships
 *  (JetBrains Mono, the Nerd Font symbols) is not known to it until these rules are handed over. A sheet that cannot be read is skipped. */
export function fontFaceRules(doc: Document): string[] {
  const rules: string[] = [];
  for (const sheet of Array.from(doc.styleSheets)) {
    try {
      for (const rule of Array.from(sheet.cssRules)) if (rule.constructor.name === "CSSFontFaceRule" || rule.cssText.startsWith("@font-face")) rules.push(rule.cssText);
    } catch { /* a cross-origin sheet */ }
  }
  return rules;
}
