// A ```mermaid fence in an answer, drawn by Pele into a canvas of its own (see
// src/web/mermaid.ts for the policy and the lazy load). Pele is mounted, not
// rendered to a string, because mount measures the column and redraws when it
// narrows — a phone, or the side pane opening. Three things are awui's and not
// Pele's:
//  - the page's CSP is style-src 'self', which refuses the style attributes the
//    browser parses out of the SVG, so they are taken out of the markup and set
//    again through the CSSOM, which the policy allows (the SVG keeps its own
//    layout and colours that way);
//  - Pele reports a parse error by dimming the diagram it kept and printing its
//    own line inside the canvas; a streamed answer is half-written most of the
//    time, so the diagram stays at full strength and the source plus a quiet
//    note under the card say what happened, once the answer has settled;
//  - while the answer streams the text is redrawn at most every 70 ms, so a
//    token-by-token reply does not re-parse the diagram on every chunk.
import { useEffect, useRef, useState } from "react";
import type { MountOptions, Mounted } from "pele/lazy";
import { IconCopy } from "../icons.js";
import { loadPele, MERMAID_MAX_ZOOM, mermaidNote, mermaidOptions, nextMermaidId, rejectedMermaid, rejectionOf, takeStyles, type DiagramRejection } from "../mermaid.js";
import { CopyButton } from "./CopyButton.js";
import { animateMermaidLayout, centresOf } from "../mermaid-motion.js";
import { durationMs, motionOff } from "../morph.js";

/** The least time between two redraws while the answer streams. */
const REDRAW_MS = 70;

/** Pele's SVG as a node the page may keep: its style declarations are refused when parsed, and set through the CSSOM instead. */
function adoptSvg(markup: string): Node {
  const { markup: plain, styles } = takeStyles(markup);
  const root = document.importNode(new DOMParser().parseFromString(plain, "image/svg+xml").documentElement, true);
  if (root.localName !== "svg") throw new Error("The diagram did not come back as an SVG");
  // The emptied attributes mark the elements the declarations belong to, in document order.
  const holders = [...(root.hasAttribute("style") ? [root] : []), ...root.querySelectorAll<HTMLElement>("[style]")];
  holders.forEach((el, i) => {
    el.style.cssText = styles[i] ?? "";
  });
  return root;
}

export function MermaidDiagram({ code, streaming }: { code: string; streaming: boolean }) {
  const [id] = useState(nextMermaidId);
  const [drawn, setDrawn] = useState(false);
  const [failure, setFailure] = useState<{ source: string; rejection: DiagramRejection } | null>(null);
  const [showSource, setShowSource] = useState(false);
  const [zoomState, setZoomState] = useState<{ scale: number; fit: number } | null>(null);
  const host = useRef<HTMLDivElement>(null);
  const mounted = useRef<Mounted | null>(null);
  const destroyed = useRef(false);
  const motionDone = useRef<(() => void) | null>(null);
  // Draws run one after another, so the picture always belongs to the last text queued.
  const queue = useRef<Promise<void>>(Promise.resolve());
  const painted = useRef(0);

  /** Pele owns the transform; the controls read its latest scale into React after every gesture. */
  function syncZoom(): void {
    const zoom = mounted.current?.zoom;
    setZoomState(zoom ? { scale: zoom.scale, fit: zoom.fit } : null);
  }

  function zoomBy(factor: number): void {
    mounted.current?.zoom?.zoomBy(factor);
    syncZoom();
  }

  function resetZoom(): void {
    mounted.current?.zoom?.reset();
    syncZoom();
  }

  useEffect(() => {
    const wait = streaming ? Math.max(0, REDRAW_MS - (performance.now() - painted.current)) : 0;
    const timer = window.setTimeout(() => {
      painted.current = performance.now();
      queue.current = queue.current.then(() => paint(code)).catch(() => undefined);
    }, wait);
    return () => window.clearTimeout(timer);
    // The text and its settled flag alone: the paint reads the rest from refs.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [code, streaming]);

  useEffect(
    () => () => {
      destroyed.current = true;
      motionDone.current?.();
      motionDone.current = null;
      mounted.current?.destroy();
      mounted.current = null;
    },
    [],
  );

  /** Draw `source` into the canvas, mounting Pele on the first paint. */
  async function paint(source: string): Promise<void> {
    const el = host.current;
    if (!el || destroyed.current) return;
    const options: MountOptions = {
      ...mermaidOptions(id),
      sanitize: adoptSvg,
      onRender: () => {
        setDrawn(true);
        setFailure(null);
        syncZoom();
      },
      onError: (error: unknown) => {
        // Pele dims the diagram it keeps while its own error line is up; ours is under the card.
        el.querySelector<SVGElement>("svg")?.style.removeProperty("opacity");
        setFailure({ source, rejection: rejectionOf(error) });
      },
    };
    try {
      const instance = mounted.current;
      if (instance) {
        const previous = el.querySelector<SVGSVGElement>("svg");
        const before = previous ? centresOf(previous) : new Map();
        instance.update(source, options);
        motionDone.current?.();
        const after = el.querySelector<SVGSVGElement>("svg");
        if (after) motionDone.current = animateMermaidLayout(after, before, centresOf(after), previous);
        syncZoom();
        return;
      }
      const pele = await loadPele();
      if (destroyed.current || !host.current || mounted.current) return;
      const fresh = await pele.mountAsync(host.current, source, options);
      // The answer may have left the page while the chunk loaded: hand the instance back, not a leak.
      if (destroyed.current) fresh.destroy();
      else {
        mounted.current = fresh;
        const diagram = el.querySelector<SVGSVGElement>("svg");
        // First mount is a plain fade, never a match-by-id flight.
        diagram?.animate([{ opacity: 0 }, { opacity: 1 }], { duration: motionOff() ? 0 : diagram ? durationMs(diagram, "--dur-enter", 180) : 180, easing: "cubic-bezier(0.16, 1, 0.3, 1)" });
        syncZoom();
      }
    } catch (error) {
      if (!destroyed.current) setFailure({ source, rejection: rejectionOf(error) });
    }
  }

  // The failure belongs to the text it came from: newer text keeps the answer quiet until it draws or fails too.
  const rejected = failure && failure.source === code ? rejectedMermaid(code, failure.rejection, !streaming) : null;
  const note = rejected ? mermaidNote(rejected, !streaming) : null;
  const fit = zoomState?.fit ?? 1;
  const zoomed = zoomState !== null && zoomState.scale > zoomState.fit * 1.001;
  const zoomAvailable = zoomState !== null && (fit < 0.999 || zoomed);
  const zoomAtMax = (zoomState?.scale ?? fit) >= Math.max(fit, MERMAID_MAX_ZOOM) * 0.999;
  return (
    <div className="mermaid-diagram pele-diagram" data-testid="mermaid-diagram">
      <div className="code-head">
        <span className="code-lang">Mermaid</span>
        <div className="code-actions">
          {note === null ? (
            <button
              type="button"
              className="code-action"
              aria-pressed={showSource}
              title={showSource ? "Show the diagram" : "Show the mermaid source"}
              onClick={() => setShowSource(!showSource)}
            >
              Source
            </button>
          ) : null}
          {note === null && zoomAvailable ? (
            <>
              <button type="button" className="code-action" aria-label="Zoom diagram out" title="Zoom diagram out" disabled={!zoomed} onClick={() => zoomBy(1 / 1.5625)}>
                Zoom out
              </button>
              <button type="button" className="code-action" aria-label="Zoom diagram in" title="Zoom diagram in" disabled={zoomAtMax} onClick={() => zoomBy(1.5625)}>
                Zoom in
              </button>
              {zoomed ? (
                <button type="button" className="code-action" aria-label="Reset diagram zoom" title="Reset diagram zoom" onClick={resetZoom}>
                  Reset
                </button>
              ) : null}
            </>
          ) : null}
          <CopyButton
            className="code-action"
            iconSize={13}
            label="Copy mermaid source"
            title="Copy mermaid source"
            icon={<IconCopy size={13} />}
            onCopy={() => navigator.clipboard?.writeText(code.replace(/\n$/, ""))}
          />
        </div>
      </div>
      {/* Hidden, not unmounted, while the source or a note is up: Pele redraws by itself when the canvas has a width again. */}
      <div className="mermaid-canvas" data-testid="mermaid-svg" hidden={note !== null || showSource} onPointerUp={syncZoom} onPointerCancel={syncZoom} onWheel={syncZoom} onKeyUp={syncZoom}>
        <div ref={host} />
      </div>
      {note !== null || showSource || !drawn ? (
        <pre className="mermaid-source">
          <code>{code.replace(/\n$/, "")}</code>
        </pre>
      ) : null}
      {note === null ? null : (
        <div className="mermaid-note" data-testid="mermaid-note">
          {note}
        </div>
      )}
    </div>
  );
}
