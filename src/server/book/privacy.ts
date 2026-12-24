/**
 * Credential shapes the memory book refuses or blanks, ported from pi-book's
 * privacy.ts. Kept as two regexes because they guard different things: a note
 * carrying a secret is refused, while an appendix body has tokens blanked so
 * one stray key in a long log does not lose the rest of the page.
 */
export const SECRET =
  /(Bearer\s+[a-zA-Z0-9._~+/-]{12,}|sk-[A-Za-z0-9_-]{16,}|gh[pousr]_[A-Za-z0-9]{20,}|github_pat_[A-Za-z0-9_]{20,}|AKIA[0-9A-Z]{16}|xox[baprs]-[A-Za-z0-9-]{10,}|-----BEGIN [A-Z ]*PRIVATE KEY|eyJ[A-Za-z0-9_-]{20,}\.[A-Za-z0-9_-]{10,}|\b[a-f0-9]{40,}\b|(?:api[_-]?key|token|secret|password)\s*[:=]\s*\S{8,})/i;

/**
 * Credentials inside an appendix body are blanked rather than refusing the
 * page: logs are long and one stray token should not lose the rest. Bare
 * 40-hex strings stay (in logs they are commit ids); a private key refuses it.
 */
export const REDACT =
  /(Bearer\s+[a-zA-Z0-9._~+/-]{12,}|sk-[A-Za-z0-9_-]{16,}|gh[pousr]_[A-Za-z0-9]{20,}|github_pat_[A-Za-z0-9_]{20,}|AKIA[0-9A-Z]{16}|xox[baprs]-[A-Za-z0-9-]{10,}|eyJ[A-Za-z0-9_-]{20,}\.[A-Za-z0-9_-]{10,}(?:\.[A-Za-z0-9_-]+)?|(?:api[_-]?key|token|secret|password)\s*[:=]\s*\S{8,})/gi;

export function looksSecret(text: string): boolean {
  return SECRET.test(text);
}
