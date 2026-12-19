import { describe, expect, it } from "vitest";
import { imageNoteLine, withoutImageNotes } from "../../src/shared/image-note.js";

describe("image notes", () => {
  it("are taken out of the prompt the person sees, wherever they sit", () => {
    const note = imageNoteLine("/tmp/awui-pastes/x/a.png");
    expect(withoutImageNotes(`describe it\n\n${note}\n${imageNoteLine("/tmp/awui-pastes/x/b.png")}`)).toBe("describe it");
    expect(withoutImageNotes(`${note}\n\ndescribe it`)).toBe("describe it");
    expect(withoutImageNotes(note)).toBe("");
  });
  it("leave a person's own bracketed text alone", () => {
    expect(withoutImageNotes("[Image is saved as] is a phrase I typed")).toBe("[Image is saved as] is a phrase I typed");
  });
});
