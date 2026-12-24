// One copy of the golden memory-book fixture for every test: the TS and Rust
// suites both copy tests/fixtures/book (Rust reads the same directory through
// CARGO_MANIFEST_DIR), so a format change edits one book, not two that can drift.
import { cpSync, mkdtempSync } from "node:fs";
import { tmpdir } from "node:os";
import path from "node:path";

export const BOOK_FIXTURE = path.resolve(import.meta.dirname, "book");

/** A fresh temp folder holding a copy of the fixture book. The caller removes it. */
export function copyBookFixture(prefix = "awui-book-"): string {
  const dir = mkdtempSync(path.join(tmpdir(), prefix));
  cpSync(BOOK_FIXTURE, dir, { recursive: true });
  return dir;
}
