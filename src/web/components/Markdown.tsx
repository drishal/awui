// Answers and prompts as Markdown (GitHub-flavoured), rendered safely: raw
// HTML is shown as the text it is — nothing here parses it into elements —
// links are http(s)/mailto only and open in a new tab, and remote images never
// load (their alt text and URL show instead). Code blocks get a header (language,
// Wrap, Copy), and Run on a one-line shell block in a finished answer; a mermaid
// fence is drawn as a diagram instead (MermaidDiagram.tsx).
import { Fragment, memo, useEffect, useMemo, useRef, useState, type ClassAttributes, type HTMLAttributes, type ReactElement } from "react";
import ReactMarkdown, { type Components } from "react-markdown";
import type { Element as HastElement } from "hast";
import type { PluggableList } from "unified";
import remarkGfm from "remark-gfm";
import { isMermaidFence } from "../mermaid.js";
import { markdownBlocks } from "../markdown-blocks.js";
import { streamTail } from "../stream-tail.js";
import { fadeStreamingWords } from "../stream-fade.js";
import { revealCut, revealStep } from "../stream-pace.js";
import { motionOff } from "../morph.js";
import { CodeBlock } from "./CodeBlock.js";
import { MermaidDiagram } from "./MermaidDiagram.js";

const SAFE_SCHEMES = new Set(["http:", "https:", "mailto:"]);

// GFM allows a single tilde to strike (`singleTilde`), but prose uses "~" for
// "about": "~5% and ~10%" paired two of them and struck the text between.
// Two tildes still strike; one reads as the approximation it was written as.
const REMARK: PluggableList = [[remarkGfm, { singleTilde: false }]];

/** Allow only http, https, and mailto links; everything else becomes inert. */
export function safeUrl(url: string): string {
  try {
    const parsed = new URL(url, "https://invalid.local/");
    if (parsed.origin === "https://invalid.local") return "";
    return SAFE_SCHEMES.has(parsed.protocol) ? url : "";
  } catch {
    return "";
  }
}

const components: Components = {
  a: ({ href, children }) =>
    href ? (
      <a href={href} target="_blank" rel="noopener noreferrer nofollow">
        {children}
      </a>
    ) : (
      <span>{children}</span>
    ),
  // Remote images are off: show the alt text and the URL instead of loading it.
  img: ({ alt, src }) => (
    <span className="md-image" title={typeof src === "string" ? src : undefined}>
      [image{alt ? `: ${alt}` : ""}]
    </span>
  ),
  table: ({ children }) => (
    <div className="md-table">
      <table>{children}</table>
    </div>
  ),
};

interface Hast {
  type: string;
  tagName?: string;
  value?: string;
  properties?: { className?: unknown };
  children?: Hast[];
}

const hastText = (node: Hast | undefined): string => (node ? (node.value ?? "") + (node.children ?? []).map(hastText).join("") : "");

/** Code blocks with a header, and Run on one-line shell blocks when `allowRun` (a finished answer); `streaming` holds back their colours and numbers. */
function withCode(allowRun: boolean, streaming: boolean): Components {
  return {
    ...components,
    pre: ({ node, children }) => {
      const code = (node as Hast | undefined)?.children?.find((c) => c.tagName === "code");
      const classes = Array.isArray(code?.properties?.className) ? (code.properties.className as string[]) : [];
      const lang = classes.find((c) => c.startsWith("language-"))?.slice(9) ?? null;
      // A mermaid fence is drawn (src/web/mermaid.ts lazy-loads Pele); every other block stays text.
      if (isMermaidFence(lang)) return <MermaidDiagram code={hastText(code)} streaming={streaming} />;
      return (
        <CodeBlock lang={lang} code={hastText(code)} allowRun={allowRun} streaming={streaming}>
          {children}
        </CodeBlock>
      );
    },
  };
}

/**
 * The streaming text at a steady typing pace: chunks the harness sends in bursts are drawn as a smooth flow
 * (stream-pace.ts), two frames a tick so a long answer is not re-parsed sixty times a second. A settled answer,
 * reduced motion, or a stream opened part-way (a reopened running chat) shows everything at once.
 */
function usePacedText(text: string, streaming: boolean): string {
  const [shown, setShown] = useState(text.length);
  const latest = useRef(text);
  latest.current = text;
  const paced = streaming && !motionOff();
  useEffect(() => {
    if (!paced) { setShown(latest.current.length); return; }
    let last = performance.now();
    let timer = 0;
    const tick = () => {
      const now = performance.now();
      const dt = now - last;
      last = now;
      setShown((current) => {
        const target = latest.current.length;
        return current > target ? target : revealStep(current, target, dt);
      });
      timer = window.setTimeout(tick, 32);
    };
    timer = window.setTimeout(tick, 32);
    return () => window.clearTimeout(timer);
  }, [paced]);
  if (!paced || shown >= text.length) return text;
  return revealCut(text, shown);
}

/** One piece of an answer already rendered, and what it was rendered from. */
interface Piece {
  text: string;
  parts: Components;
  fade: PluggableList;
  element: ReactElement;
}

const NO_FADE: PluggableList = [];

function MarkdownImpl({ text, allowRun = false, streaming = false }: { text: string; allowRun?: boolean; streaming?: boolean }) {
  // This mount opens at the stream's start. After a reload, a turn that was already streaming draws in full.
  const [live] = useState(streaming);
  const parts = useMemo(() => {
    const base = withCode(allowRun, streaming);
    // Only a live stream's marked words need the neutral wrapper. Older wrappers stay in their ordinal slot,
    // so react-markdown's span key is stable even as the helper drops the class from an older word.
    return live ? { ...base, span: ({ node: _node, ...props }: ClassAttributes<HTMLSpanElement> & HTMLAttributes<HTMLSpanElement> & { node?: HastElement }) => <span {...props} /> } : base;
  }, [allowRun, streaming, live]);
  // While it streams, the frame holds back (or closes) the marker it is part-way through: a token of a bold
  // span must not draw its "**", and a bold word should arrive bold rather than plain until the closer comes.
  const paced = usePacedText(text, streaming);
  const shown = streaming ? streamTail(paced) : paced;
  const fade = useMemo<PluggableList>(() => streaming && live && !motionOff() ? [[() => fadeStreamingWords]] : NO_FADE, [streaming, live]);
  // An answer that streamed here is drawn in pieces (markdown-blocks.ts), and a finished piece keeps its element, so
  // a new word parses and reconciles only the last one. Any other answer is one piece. ReactMarkdown is a plain
  // function of its options, called here so its element can be kept.
  const kept = useRef<Piece[]>([]);
  const blocks = live ? markdownBlocks(shown) : [shown];
  const pieces = blocks.map((block, i): Piece => {
    const faded = i === blocks.length - 1 ? fade : NO_FADE;
    const before = kept.current[i];
    if (before && before.text === block && before.parts === parts && before.fade === faded) return before;
    return { text: block, parts, fade: faded, element: ReactMarkdown({ remarkPlugins: REMARK, rehypePlugins: faded, skipHtml: false, urlTransform: safeUrl, components: parts, children: block }) };
  });
  kept.current = pieces;
  return (
    <div className="md">
      {/* No rehype-raw: without it react-markdown has no path from markdown to
          elements, so an agent's `<details>` or `<script>` comes out escaped
          rather than being dropped (an answer quoting a tag used to lose it). */}
      {pieces.map((piece, i) => (
        <Fragment key={i}>
          {i > 0 ? "\n" : null}
          {piece.element}
        </Fragment>
      ))}
    </div>
  );
}

export const Markdown = memo(MarkdownImpl);
