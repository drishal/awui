// The closed-at-first-paint dialogs and side pane are lazy chunks (lazy-panels.ts), so the main
// bundle stays small; each is a lazy component with a warm() that fetches its chunk.
import { describe, expect, it } from "vitest";
import * as panels from "../../src/web/components/lazy-panels.js";

describe("the lazy panels", () => {
  it("exposes a lazy component and a warm function for each panel", () => {
    for (const name of ["CommandPalette", "ShortcutSheet", "WorkspacePicker", "ProjectSearch", "SidePane"] as const) {
      const Component = panels[name];
      const warm = panels[`warm${name}` as const];
      expect(Component).toBeDefined();
      expect((Component as unknown as { $$typeof?: symbol }).$$typeof).toBe(Symbol.for("react.lazy"));
      expect(typeof warm).toBe("function");
      expect(() => warm()).not.toThrow();
    }
  });
});
