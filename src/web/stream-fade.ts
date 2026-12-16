// A stream's small live window: every word in the final block keeps an ordinal wrapper, but only the newest twelve
// get the fade class. The class-less wrappers are what stop React recycling a fading word's DOM when the window moves.
// They contain no whitespace or styles, so copying stays unchanged and older words read as ordinary text. The whole
// marker pass is absent for settled, reduced-motion and reopened streams: those never get even the neutral wrappers.
import type { Element, ElementContent, Root, RootContent, Text } from "hast";

/** A word's source ordinal inside its block, stable as older words leave this twelve-word review window. */
export const STREAM_WORD = "dataStreamWord";
const LIVE_WORDS = 12;

function isElement(node: RootContent | ElementContent): node is Element {
  return node.type === "element";
}

/** Inline code must not draw a faded word. Code's words do not widen the window for the prose around them. */
function forbidden(node: RootContent | ElementContent): boolean {
  return isElement(node) && (node.tagName === "code" || node.tagName === "pre");
}

function wordCount(node: RootContent | ElementContent, hidden = false): number {
  if (node.type === "text") {
    if (hidden) return 0;
    return node.value.match(/\S+/g)?.length ?? 0;
  }
  const skip = hidden || forbidden(node);
  if (isElement(node)) return node.children.reduce((count, child) => count + wordCount(child, skip), 0);
  return 0;
}

function markWords(parent: Element, settleBefore: number, cursor = { seen: 0 }): void {
  if (forbidden(parent)) return;
  const children = parent.children.flatMap((child): ElementContent[] => {
    if (child.type !== "text") {
      if (isElement(child)) markWords(child, settleBefore, cursor);
      return [child];
    }
    // Empty separators are dropped, then restored at their exact positions: no whitespace is put in a span.
    return child.value.split(/(\s+)/).filter(Boolean).map((piece): ElementContent => {
      if (!piece.trim()) return { type: "text", value: piece };
      const ordinal = cursor.seen++;
      return {
        type: "element",
        tagName: "span",
        properties: { [STREAM_WORD]: String(ordinal), className: ordinal >= settleBefore ? ["stream-word"] : undefined },
        children: [{ type: "text", value: piece } satisfies Text],
      };
    });
  });
  parent.children = children;
}

/**
 * Mark the last twelve eligible words in the tree's final block for a short opacity entrance. Ordinal wrappers
 * keep the generated span key stable as the class slides forward; code and earlier blocks keep their text nodes.
 */
export function fadeStreamingWords(tree: Root): void {
  const last = [...tree.children].reverse().find((node) => node.type !== "text" || Boolean(node.value.trim()));
  if (!last || !isElement(last)) return;
  markWords(last, Math.max(0, wordCount(last) - LIVE_WORDS));
}
