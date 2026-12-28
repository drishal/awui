// The composer's image tags (image-tags.ts): each one's recorded place is where the tag stands in the draft.
import { describe, expect, it } from "vitest";
import { insertImageRefs } from "../../src/web/image-tags.js";

const tags = (draft: { text: string; refs: Array<{ id: number; start: number; length: number }> }) =>
  draft.refs.map((ref) => [ref.id, draft.text.slice(ref.start, ref.start + ref.length)]);

describe("adding images to a draft", () => {
  it("sets a tag off from the word before it, and still knows where it starts", () => {
    const draft = insertImageRefs("look at this", [], 12, [7]);
    expect(draft.text).toBe("look at this [Image #1] ");
    expect(draft.caret).toBe(draft.text.length);
    expect(tags(draft)).toEqual([[7, "[Image #1]"]]);
  });

  it("adds several in a row, and the next ones after them", () => {
    const first = insertImageRefs("see ", [], 4, [7, 8]);
    expect(first.text).toBe("see [Image #1] [Image #2] ");
    const second = insertImageRefs(first.text, first.refs, first.caret, [9]);
    expect(second.text).toBe("see [Image #1] [Image #2] [Image #3] ");
    expect(tags(second)).toEqual([[7, "[Image #1]"], [8, "[Image #2]"], [9, "[Image #3]"]]);
  });

  it("moves the tags after the caret along", () => {
    const first = insertImageRefs("", [], 0, [7]);
    const second = insertImageRefs(first.text, first.refs, 0, [8]);
    expect(second.text).toBe("[Image #2] [Image #1] ");
    expect(tags(second)).toEqual([[7, "[Image #1]"], [8, "[Image #2]"]]);
  });

  it("leaves the draft alone when there is nothing to add", () => {
    expect(insertImageRefs("words", [], 5, [])).toEqual({ text: "words", refs: [], caret: 5 });
  });
});
