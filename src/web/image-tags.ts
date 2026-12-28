// Keeps an inline Image #N reference truthful when its real attachment is removed.
// The tag's stable identity lives in metadata, not its short display ordinal, so no UUID is
// written into the prompt the user reads or the harness receives. Only a Composer-owned,
// prepared image gets one of these ranges; ordinary typed text never becomes an attachment.
import { imageRef, type ImageRefRange } from "./draft-chips.js";
import { insertReference } from "./file-drop.js";
export type ImageTokenScope = { text: string; refs: ImageRefRange[] };

export function removeImageRefAt(text: string, current: readonly ImageRefRange[], start: number): ImageTokenScope {
  const ref = current.find(r => r.start === start);
  if (!ref) throw new Error("Unknown image-token range");
  const before = text.slice(0, ref.start);
  const after = text.slice(ref.start + ref.length);
  const collapsed = before.endsWith(" ") && after.startsWith(" ") ? before + after.slice(1) : before + after;
  const removed = text.length - collapsed.length;
  const remaining = current.filter(r => r !== ref).map(r => r.start > ref.start ? { ...r, start: r.start - removed } : { ...r });
  return normalizeImageTags(collapsed, remaining);
}

/** A tag for each image in `ids`, one after the other from `caret`: the draft, every tag's place in it, and the caret after them. */
export function insertImageRefs(text: string, current: readonly ImageRefRange[], caret: number, ids: readonly number[]): ImageTokenScope & { caret: number } {
  let next = text;
  let at = Math.min(caret, text.length);
  let refs = current.map((ref) => ({ ...ref }));
  for (const id of ids) {
    const token = imageRef(refs.length + 1);
    const inserted = insertReference(next, at, at, token);
    const added = inserted.text.length - next.length;
    // The tag starts a character later when it had to be set off from a word before it.
    const start = inserted.text.startsWith(token, at) ? at : at + 1;
    refs = refs.map((ref) => (ref.start >= at ? { ...ref, start: ref.start + added } : ref));
    refs.push({ id, start, length: token.length });
    next = inserted.text;
    at = inserted.caret;
  }
  return { text: next, refs, caret: at };
}

export function normalizeImageTags(text: string, current: readonly ImageRefRange[]): ImageTokenScope {
  const live = current.filter(r => r.id > 0 && /^\[Image #\d+\]$/.test(text.slice(r.start, r.start + r.length))).sort((a, b) => a.start - b.start);
  let result = text;
  for (let i = live.length - 1; i >= 0; i--) {
    const range = live[i] as ImageRefRange;
    const desired = imageRef(i + 1);
    result = result.slice(0, range.start) + desired + result.slice(range.start + range.length);
  }
  return { text: result, refs: live.map((range, index) => ({ ...range, length: imageRef(index + 1).length })) };
}

/** Move or drop a reference from an actual text change made adjacent to or within the tag. */
export function refsAfterTextEdit(previous: readonly ImageRefRange[], before: string, after: string): ImageRefRange[] {
  let start = 0;
  while (start < before.length && start < after.length && before[start] === after[start]) start++;
  let trailing = 0;
  while (trailing < before.length - start && trailing < after.length - start && before[before.length - 1 - trailing] === after[after.length - 1 - trailing]) trailing++;
  return previous.map(ref => ref.start >= before.length - trailing ? { ...ref, start: ref.start + after.length - before.length } : { ...ref }).filter(ref => /^\[Image #\d+\]$/.test(after.slice(ref.start, ref.start + ref.length)));
}
