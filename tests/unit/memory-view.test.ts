// The client view over the book's wire rows, before its component draws it.
import { describe, expect, it } from "vitest";
import type { MemoryList } from "../../src/shared/memory.js";
import { bulletsOf, countWords, filterMemory, memoryChangeWords, memoryDocumentRows, memoryGroups, memoryHitGroups, memoryQuery, memorySections } from "../../src/web/memory.js";

const list: MemoryList = {
  chapters: [
    { rel: "user/preferences.md", scope: "user", chapter: "preferences", title: "Preferences", summary: "How you work", sections: ["Style"], notes: 2 },
    { rel: "projects/github-com-drishal-awui/decisions.md", scope: "project", project: "github-com-drishal-awui", chapter: "decisions", title: "Decisions", summary: "Choices", sections: ["UI"], notes: 1 },
  ],
  appendices: [
    { rel: "user/appendix/port-evidence.md", scope: "user", summary: "Port evidence", date: "2026-12-24" },
    { rel: "projects/github-com-drishal-awui/appendix/ui.md", scope: "project", project: "github-com-drishal-awui", summary: "UI check", date: "2026-12-25" },
  ],
  hits: [
    { rel: "user/preferences.md", section: "Style", text: "## Style\n- concise", score: 4 },
    { rel: "user/preferences.md", section: "Style", text: "- concise", score: 3 },
    { rel: "user/appendix/port-evidence.md", section: "", text: "# Port evidence", score: 2 },
  ],
};

describe("memory view", () => {
  it("groups You and project chapters with appendices under the same ids", () => {
    const groups = memoryGroups(list);
    expect(groups.you.map((c) => c.rel)).toEqual(["user/preferences.md", "user/appendix/port-evidence.md"]);
    expect(groups.projects).toHaveLength(1);
    expect(groups.projects[0]?.id).toBe("github-com-drishal-awui");
    expect(groups.projects[0]?.chapters.map((c) => c.appendix)).toEqual([false, true]);
  });

  it("makes appendices a real local filter and scopes project searches", () => {
    expect(filterMemory(list, "appendices").chapters).toEqual([]);
    expect(filterMemory(list, "appendices").appendices).toHaveLength(2);
    expect(filterMemory(list, "user").appendices).toEqual([]);
    expect(filterMemory(list, "project").appendices.map((a) => a.scope)).toEqual(["user", "project"]);
    expect(filterMemory(list, "user").chapters.map((c) => c.scope)).toEqual(["user"]);
    expect(filterMemory(list, "all")).toEqual(list);
    expect(memoryQuery("project", "github-com-drishal-awui", "  compact  ")).toEqual({ scope: "project", project: "github-com-drishal-awui", query: "compact" });
    expect(memoryQuery("all", undefined, "x")).toEqual({});
  });

  it("groups hits by chapter and section without inventing a heading", () => {
    const groups = memoryHitGroups(list);
    expect(groups).toHaveLength(2);
    expect(groups[0]?.title).toBe("Preferences");
    expect(groups[0]?.sections.map((h) => h.section)).toEqual(["Style", "Style"]);
    expect(groups[1]?.title).toBe("Port evidence");
    expect(groups[1]?.sections[0]?.section).toBe("");
  });

  it("splits book h2 sections and gives edit controls the exact full note line", () => {
    const sections = memorySections("# Preferences\n\n## Style\n- 2026-12-24 · concise\n- no filler\n\n## Environment\n- NixOS\n");
    expect(sections.map((s) => s.heading)).toEqual(["Style", "Environment"]);
    expect(sections[0]?.rows[1]).toMatchObject({ label: "no filler", note: "no filler", edit: true });
    expect(memoryDocumentRows("# Evidence\nplain markdown")).toEqual([{ heading: "Document", text: "# Evidence\nplain markdown", rows: [] }]);
    expect(memoryDocumentRows("---\nsummary: Evidence\n---\n# Evidence\nplain markdown")[0]?.text).toBe("# Evidence\nplain markdown");
    expect(bulletsOf("- date · note\nnot a bullet")).toEqual(["date · note"]);
  });

  it("words counts and change rows", () => {
    expect(countWords(1, "chapter")).toBe("1 chapter");
    expect(countWords(2, "appendix")).toBe("2 appendices");
    expect(memoryChangeWords({ id: "c", at: 1, kind: "edit", rel: "user/preferences.md", note: "Added: concise", undone: false })).toBe("Note added: Added: concise");
    expect(memoryChangeWords({ id: "c", at: 1, kind: "edit", rel: "user/preferences.md", note: "Deleted: concise", undone: false })).toBe("Note deleted: Deleted: concise");
  });
});
