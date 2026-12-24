/**
 * Phase 0 book format: the golden fixture round-trips byte for byte, every
 * parsed shape matches, privacy vectors refuse/redact as pi-book does, and
 * the note ops report their refusals (ambiguous match, reword) exactly.
 */
import { cpSync, mkdtempSync, readFileSync, readdirSync, rmSync, statSync } from "node:fs";
import { tmpdir } from "node:os";
import path from "node:path";
import { afterEach, describe, expect, it } from "vitest";
import { Book, projectId } from "../../src/server/book/book.js";
import { looksSecret, REDACT } from "../../src/server/book/privacy.js";
import { cleanFact, kebab, normalize, overlap, parseJournal, parseOps, quoted } from "../../src/server/book/text.js";
import { applyOps } from "../../src/server/book/text.js";

const FIXTURE = path.resolve(import.meta.dirname, "../fixtures/book");
const dirs: string[] = [];
function copyFixture(): Book {
  const dir = mkdtempSync(path.join(tmpdir(), "awui-book-"));
  dirs.push(dir);
  cpSync(FIXTURE, dir, { recursive: true });
  return new Book(dir);
}
afterEach(() => {
  while (dirs.length) rmSync(dirs.pop() as string, { recursive: true, force: true });
});

describe("the golden fixture book", () => {
  it("reads then serializes every file to identical bytes, unknown lines included", () => {
    const book = copyFixture();
    const files = ["user/preferences.md", "user/hand-edited.md", "projects/awui/decisions.md", "projects/awui/journal.md", "user/appendix/debug-session.md", "INDEX.md"];
    for (const rel of files) {
      const bytes = readFileSync(path.join(book.root, rel));
      const chapter = book.parse(rel, rel.startsWith("user/") ? "user" : "project", rel.startsWith("projects/") ? "awui" : undefined);
      if (rel.endsWith("preferences.md") || rel.endsWith("hand-edited.md") || rel.endsWith("decisions.md") || rel.endsWith("journal.md")) {
        expect(chapter, rel).toBeDefined();
        expect(Buffer.from(Book.serialize(chapter!), "utf8").equals(bytes), rel).toBe(true);
      }
    }
    expect(book.readText("user/hand-edited.md")).toContain("<!-- keep this comment verbatim -->");
    expect(book.readText("user/hand-edited.md")).toContain("  continuation line kept as written");
  });

  it("parses chapters, sections, journal entries, appendices and hand-edited lines", () => {
    const book = copyFixture();
    const chapters = book.chapters();
    expect(chapters.map((c) => c.rel)).toEqual([
      "user/hand-edited.md",
      "user/preferences.md",
      "projects/awui/decisions.md",
      "projects/awui/journal.md",
    ]);
    const prefs = book.parse("user/preferences.md", "user")!;
    expect(prefs.summary).toBe("How the user likes to work");
    expect(prefs.title).toBe("Preferences");
    expect(prefs.sections.map((s) => s.heading)).toEqual(["Workflow", "Editor"]);
    expect(prefs.sections[0]?.text).toContain("- 2026-10-30 · Uses bg_task");
    const hand = book.parse("user/hand-edited.md", "user")!;
    expect(hand.summary).toBe("A chapter edited by hand, with lines the parser does not understand");
    expect(hand.sections.map((s) => s.heading)).toEqual(["Notes", "Trailing"]);
    const journal = book.journal("awui");
    expect(journal.map((e) => [e.date, e.sid, e.bullets.length])).toEqual([
      ["2026-11-20", "abc12345", 2],
      ["2026-11-21", "def67890", 2],
    ]);
    const apps = book.appendices();
    expect(apps.map((a) => [a.rel, a.summary, a.date, a.session])).toEqual([["user/appendix/debug-session.md", "A debug session about a stale cache", "2026-11-22", "abc12345"]]);
    expect(apps[0]?.body).toContain("The cache key was stale");
  });

  it("keeps the layout and lock file modes private", () => {
    const book = new Book(mkdtempSync(path.join(tmpdir(), "awui-book-empty-")));
    dirs.push(book.root);
    book.ensure();
    book.add("user", "preferences", "Workflow", "Uses tabs.", { date: "2026-12-01" });
    book.writeIndex();
    expect(statSync(book.root).mode & 0o777).toBe(0o700);
    expect(statSync(path.join(book.root, "user/preferences.md")).mode & 0o777).toBe(0o600);
    expect(statSync(path.join(book.root, ".write.lock")).mode & 0o777).toBe(0o600);
  });
});

describe("privacy vectors", () => {
  const secrets = [
    "Bearer " + "x".repeat(24),
    "sk-" + "a".repeat(16),
    "ghp_" + "A".repeat(20),
    "github_pat_" + "A".repeat(20),
    "AKIA" + "0".repeat(16),
    "xoxb-1234567890",
    "-----BEGIN RSA PRIVATE KEY-----",
    "eyJ" + "a".repeat(20) + "." + "b".repeat(10),
    "a".repeat(40),
    "api_key: abcdefgh",
    "password=abcdefgh",
  ];
  it("refuses every credential shape and passes ordinary prose", () => {
    for (const secret of secrets) expect(looksSecret(secret), secret).toBe(true);
    expect(looksSecret("Prefers short answers with file paths named.")).toBe(false);
    expect(looksSecret("The password is stored in your keychain, never here.")).toBe(false);
  });
  it("REDACT blanks tokens in an appendix body but keeps a bare commit id", () => {
    expect(("Use Bearer " + "x".repeat(24)).replace(REDACT, "[redacted]")).toBe("Use [redacted]");
    expect(("token=" + "y".repeat(10)).replace(REDACT, "[redacted]")).toBe("[redacted]");
    expect(("commit " + "a".repeat(40)).replace(REDACT, "[redacted]")).toBe("commit " + "a".repeat(40));
    expect(looksSecret(("Bearer " + "x".repeat(24)).replace(REDACT, "[redacted]"))).toBe(false);
  });
});

describe("pure wording rules", () => {
  it("cleans facts and kebab-cases names as pi-book does", () => {
    expect(cleanFact("- 2026-10-30 · Uses tabs.")).toBe("Uses tabs.");
    expect(cleanFact("  one   line  ")).toBe("one line");
    expect(kebab("How it — Works")).toBe("how-it-works");
    expect(kebab("!!!")).toBe("notes");
    expect(normalize("- 2026-10-30 · Uses tabs.")).toBe("uses tabs");
    expect(projectId(mkdtempSync(path.join(tmpdir(), "awui-book-scratch-")))).toBe("");
  });

  it("parses capture replies (ops and journal) and refuses bad JSON", () => {
    expect(parseOps('prose {"ops":[{"op":"add","scope":"user","chapter":"x","section":"Y","text":"z"},{"op":"nope"}]} tail')).toHaveLength(1);
    expect(parseOps("not json")).toEqual([]);
    expect(parseJournal('{"journal":["Done: x","","Done: y"]}')).toEqual(["Done: x", "Done: y"]);
    expect(parseJournal('{"journal":null}')).toBeUndefined();
    expect(parseJournal("{}")).toBeUndefined();
  });

  it("score overlapping words and require a quoted user line", () => {
    expect(overlap("uses tabs for indentation", "uses tabs")).toBeCloseTo(2 / 3);
    const transcript = "User: I prefer tabs over spaces in this repo.\nAssistant: Done.";
    expect(quoted("tabs over spaces", transcript)).toBe(true);
    expect(quoted("always use tabs", transcript)).toBe(false);
  });
});

describe("note operations and refusals", () => {
  const PROJECT = "awui";
  function withNotes(): Book {
    const book = new Book(mkdtempSync(path.join(tmpdir(), "awui-book-ops-")));
    dirs.push(book.root);
    book.ensure();
    book.add("user", "preferences", "Workflow", "Use bg_task for long jobs instead of sleep polling.", { date: "2026-10-30" });
    book.add("user", "preferences", "Workflow", "Never write sleep polling loops in bash.", { date: "2026-10-30" });
    return book;
  }

  it("resolve prefers the exact note and lists every substring match", () => {
    const book = withNotes();
    const ambiguous = book.resolve("sleep polling", [PROJECT]);
    expect(ambiguous).toHaveLength(2);
    expect(ambiguous.map((h) => h.rel)).toEqual(["user/preferences.md", "user/preferences.md"]);
    const exact = book.resolve("Use bg_task for long jobs instead of sleep polling.", [PROJECT]);
    expect(exact).toHaveLength(1);
    expect(exact[0]?.line).toContain("bg_task");
  });

  it("refuses an ambiguous delete naming both notes, then deletes the exact one", () => {
    const book = withNotes();
    const [refused] = applyOps(book, [{ op: "delete", old: "sleep polling" }], PROJECT);
    expect(refused?.ok).toBe(false);
    expect(refused?.note).toMatch(/^refused: 2 notes contain that/);
    expect(refused?.note).toMatch(/user\/preferences\.md › Use bg_task for long jobs/);
    expect(refused?.note).toMatch(/user\/preferences\.md › Never write sleep polling/);
    expect(book.bullets([PROJECT])).toHaveLength(2);
    const [done] = applyOps(book, [{ op: "delete", old: "Never write sleep polling loops in bash." }], PROJECT);
    expect(done?.ok).toBe(true);
    expect(book.bullets([PROJECT]).map((b) => b.norm)).toEqual(["use bg_task for long jobs instead of sleep polling"]);
  });

  it("refuses an update that only rewords the note and applies a real change", () => {
    const book = withNotes();
    const [reword] = applyOps(book, [{ op: "update", old: "Never write sleep polling loops in bash.", text: "Never write in bash sleep polling loops." }], PROJECT);
    expect(reword?.ok).toBe(false);
    expect(reword?.note).toBe("refused: only rewords the note");
    const [changed] = applyOps(book, [{ op: "update", old: "Never write sleep polling loops in bash.", text: "Use bg_task wait loops instead of bash sleep." }], PROJECT);
    expect(changed?.ok).toBe(true);
    expect(changed?.note).toBe("user/preferences.md");
    expect(book.bullets([PROJECT]).map((b) => b.norm)).toContain("use bg_task wait loops instead of bash sleep");
  });

  it("refuses credentials, over-long facts, empty text, and missing projects", () => {
    const book = withNotes();
    const out = applyOps(book, [
      { op: "add", scope: "user", chapter: "preferences", section: "Workflow", text: "Bearer " + "x".repeat(24) },
      { op: "add", scope: "user", chapter: "preferences", section: "Workflow", text: "x".repeat(301) },
      { op: "add", scope: "user", chapter: "preferences", section: "Workflow", text: "  " },
      { op: "add", scope: "project", chapter: "notes", section: "Notes", text: "No project here." },
    ], "");
    expect(out.map((a) => a.note)).toEqual(["refused: looks like a credential", "refused: over 300 chars", "refused: empty", "refused: no project here (temp directory)"]);
  });

  it("deletes the heading and blank line when the last bullet of a section goes", () => {
    const book = new Book(mkdtempSync(path.join(tmpdir(), "awui-book-last-")));
    dirs.push(book.root);
    book.ensure();
    book.add("user", "solo", "Only", "The only fact.", { date: "2026-10-30" });
    const hit = book.resolve("The only fact.", []);
    expect(book.change(hit[0]!, undefined)).toBe("user/solo.md");
    const raw = readFileSync(path.join(book.root, "user/solo.md"), "utf8");
    expect(raw).toBe("---\nsummary: Solo\n---\n# Solo\n");
    expect(readdirSync(path.join(book.root, ".history", "user")).some((n) => n.startsWith("solo."))).toBe(true);
  });
});
