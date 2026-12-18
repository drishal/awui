import { describe, expect, it } from "vitest";
import { DOCK_GAP, MAIN_MIN, PANE_MIN, clampDockWidths, clampPane, contextDockWidth, layoutPanes, paneBounds, paneKey, paneStyle, readPaneWidths } from "../../src/web/pane-widths.js";

const panes = [
  // Exact fixture shapes, no DOM order semantics hidden in the activation clock.
  { kind: "terminal" as const, width: 408, minimum: 320, activeAt: 1 },
  { kind: "document" as const, width: 524, minimum: 300, activeAt: 2 },
];

describe("pane widths", () => {
  it("lets a pane take the main chat's room down to its minimum, never below the pane's own", () => {
    expect(paneBounds("terminal", 600, 1000)).toEqual({ min: PANE_MIN.terminal, max: 600 + 1000 - MAIN_MIN });
    // A main chat already at its minimum leaves nothing to take: the pane cannot grow, but it can still shrink.
    expect(paneBounds("document", 500, MAIN_MIN)).toEqual({ min: PANE_MIN.document, max: 500 });
    // A squeezed window never gives a max under the min.
    expect(paneBounds("side", 200, 100).max).toBe(PANE_MIN.side);
    // The Active work detail is capped: its rows are short.
    expect(paneBounds("context", 280, 3000).max).toBe(560);
  });

  it("clamps and rounds", () => {
    const bounds = { min: 300, max: 900 };
    expect(clampPane(120, bounds)).toBe(300);
    expect(clampPane(1200, bounds)).toBe(900);
    expect(clampPane(456.6, bounds)).toBe(457);
  });

  it("keys: left widens the pane, right narrows it, Shift takes the large step", () => {
    const bounds = { min: 300, max: 900 };
    expect(paneKey("ArrowLeft", 500, bounds)).toBe(516);
    expect(paneKey("ArrowRight", 500, bounds)).toBe(484);
    expect(paneKey("ArrowLeft", 500, bounds, true)).toBe(564);
    expect(paneKey("ArrowRight", 310, bounds, true)).toBe(300);
    expect(paneKey("Home", 500, bounds)).toBe(300);
    expect(paneKey("End", 500, bounds)).toBe(900);
    expect(paneKey("Enter", 500, bounds)).toBe("reset");
    expect(paneKey("a", 500, bounds)).toBeNull();
  });

  it("lays out inset docks without charging a boundary's 12px twice", () => {
    const availableWidth = 1400;
    const result = layoutPanes({ viewportWidth: 1400, availableWidth, mainMinimum: 400, panes });
    expect(result.main).toBe(1400 - 408 - 524 - 3 * DOCK_GAP);
    expect(result.main).toBeGreaterThanOrEqual(400);
    expect(result.gapsBefore).toEqual([12, 12]);
    expect(result.trailingGap).toBe(12);
    const [terminal, document] = result.docks;
    expect(terminal!.x).toBe(result.main + DOCK_GAP);
    expect(document!.x).toBe(terminal!.x + terminal!.width + DOCK_GAP);
    expect(document!.x + document!.width + result.trailingGap).toBe(availableWidth);
    expect(result.docks.map((dock) => dock.width)).toEqual([408, 524]);
    // A stale saved width from a wide monitor yields only here, with no write to its stored width.
    const cramped = layoutPanes({ viewportWidth: 900, availableWidth: 700, mainMinimum: 200, panes: [{ kind: "github", width: 900, minimum: 340, activeAt: 2 }, { kind: "context", width: 900, minimum: 220, activeAt: 1 }] });
    expect(cramped.docks.length).toBe(1);
    // Context was activated for this layout first, GitHub is the most recently activated ordinary work pane.
    expect(cramped.docks[0]).toMatchObject({ kind: "github", width: 340 });
    expect(cramped.trailingGap).toBe(12);
  });

  it("keeps the most recently activated work pane when every requested minimum cannot fit", () => {
    const terminal = { kind: "terminal" as const, width: 320, minimum: 320, activeAt: 1 };
    const document = { kind: "document" as const, width: 300, minimum: 300, activeAt: 3 };
    // Terminal=min=320, document has only 4 extra pixels. Those 4 pixels yield to the chat's 360 floor.
    const fit = layoutPanes({ viewportWidth: 1000, availableWidth: 1016, mainMinimum: 344, panes: [terminal, document] });
    expect(fit.docks.map((dock) => dock.kind)).toEqual(["terminal", "document"]);
    expect(fit.main).toBe(360);
    expect(fit.docks.map((dock) => dock.width)).toEqual([320, 300]);
    // Replace side with GitHub below 1180: side itself is not offered at that width, but work still splits.
    const github = { kind: "github" as const, width: 340, minimum: 340, activeAt: 2 };
    // document=3 remains the most recent activation, so terminal=1 yields before github=2.
    const lastOpened = layoutPanes({ viewportWidth: 900, availableWidth: 760, mainMinimum: 360, panes: [terminal, github, document] });
    // 360 main + 340 GitHub + 300 document + 36px of air exceeds this available row; only the newest draws.
    expect(lastOpened.docks.map((dock) => dock.kind)).toEqual(["document"]);
    expect(lastOpened.hidden).toEqual(["terminal", "github"]);
    // Opening context above the work panes must not hide a live terminal or change its requested slot.
    expect(layoutPanes({ viewportWidth: 1000, availableWidth: 1000, mainMinimum: 360, panes: [terminal, { kind: "context", width: 280, minimum: 220 }] }).docks.map((dock) => dock.kind)).toEqual(["terminal", "context"]);
  });

  it("allows a single work area instead of forcing a second chat column on small desktop widths", () => {
    expect(layoutPanes({ viewportWidth: 820, availableWidth: 640, mainMinimum: 360, panes: [{ kind: "document", width: 300, minimum: 300 }] }).docks.map((dock) => dock.kind)).toEqual(["document"]);
    expect(layoutPanes({ viewportWidth: 390, availableWidth: 390, mainMinimum: 360, panes: [{ kind: "document", width: 300, minimum: 300 }] }).docks).toEqual([]);
    expect(layoutPanes({ viewportWidth: 900, availableWidth: 900, mainMinimum: 360, panes: [{ kind: "terminal", width: 320, minimum: 320, activeAt: 1 }, { kind: "document", width: 300, minimum: 300, activeAt: 2 }, { kind: "side", width: 320, minimum: 320, activeAt: 3 }] }).docks.map((dock) => dock.kind)).toEqual(["document"]);
  });

  it("honours every resize boundary from a phone through portrait to a desktop", () => {
    expect(contextDockWidth({ viewportWidth: 819, availableWidth: 1080, context: "floating", workOpen: false })).toBe(0);
    expect(contextDockWidth({ viewportWidth: 820, availableWidth: 800, context: "floating", workOpen: false })).toBe(0);
    expect(contextDockWidth({ viewportWidth: 1080, availableWidth: 1080, context: "floating", workOpen: false })).toBe(0);
    expect(contextDockWidth({ viewportWidth: 1179, availableWidth: 1200, context: "floating", workOpen: false })).toBe(0);
    expect(contextDockWidth({ viewportWidth: 1180, availableWidth: 800, context: "floating", workOpen: false })).toBe(40);
    expect(contextDockWidth({ viewportWidth: 1180, availableWidth: 800, context: "pinned", workOpen: true })).toBe(0);
    expect(contextDockWidth({ viewportWidth: 1280, availableWidth: 680, context: "pinned", workOpen: false })).toBe(256);
    // 360 main + two 220 docks + 36px of edges/gaps needs at least 836px of actual split-row room.
    expect(contextDockWidth({ viewportWidth: 1280, availableWidth: 835, context: "pinned", workOpen: false })).toBe(256);
  });

  it("clamps the context dock and the float differently: full-height dock, natural-height float", () => {
    expect(clampDockWidths({ availableWidth: 1000, mainWidth: 360, contextWidth: 560, panes: [{ kind: "terminal", width: 320, minimum: 320 }] })).toEqual({ context: 284, terminal: 320 });
    expect(clampDockWidths({ availableWidth: 1040, mainWidth: 360, contextWidth: 280, panes: [] })).toEqual({ context: 280, terminal: 0 });
  });

  it("does not confuse logical width with used space: the still 320px float is an overlay", () => {
    expect(contextDockWidth({ viewportWidth: 1080, availableWidth: 1080, context: "floating", workOpen: false })).toBe(0);
    expect(DOCK_GAP).toBe(12);
    expect(MAIN_MIN).toBe(360);
  });

  it("writes only the widths a person set, and drops stored values it cannot trust", () => {
    expect(paneStyle({ side: 640, context: 300 })).toEqual({ "--pane-side": "640px", "--pane-context": "300px" });
    expect(paneStyle({})).toEqual({});
    expect(readPaneWidths({ side: 640, terminal: "wide", github: 12, document: Number.NaN, context: 301.4, other: 500 })).toEqual({ side: 640, context: 301 });
    expect(readPaneWidths(null)).toEqual({});
    expect(readPaneWidths([1, 2])).toEqual({});
  });
});
