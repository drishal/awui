//! What a code block in an answer needs worked out: whether it can run as one shell command line,
//! its header's language name, its syntax-colour language, and when it is too large for rich display.

use crate::highlight::language_of;
use serde::{Deserialize, Serialize};

/// A shell the server can execute.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum RunShell { Bash, Sh, Zsh, Fish }

/// One runnable shell command, with one of its leading prompt markers stripped.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Runnable { pub shell: RunShell, pub command: String }

/// The shell to run a block with, or null when it is not a one-line shell block.
pub fn runnable(lang: Option<&str>, code: &str) -> Option<Runnable> {
    let shell = match lang?.to_ascii_lowercase().as_str() {
        "bash" => RunShell::Bash,
        "sh" | "shell" | "shellscript" | "console" => RunShell::Sh,
        "zsh" => RunShell::Zsh,
        "fish" => RunShell::Fish,
        _ => return None,
    };
    let command = crate::strings::trim_js(code);
    let command = if let Some(rest) = command.strip_prefix('$').filter(|rest| rest.chars().next().is_some_and(crate::strings::is_js_whitespace)) {
        let first_ws_bytes = rest.chars().next().map_or(0, char::len_utf8);
        crate::strings::trim_js_start(&rest[first_ws_bytes..])
    } else { command };
    if command.is_empty() || command.contains('\n') { return None; }
    Some(Runnable { shell, command: command.into() })
}

const LABELS: &[(&str, &str)] = &[
    ("js", "JavaScript"), ("javascript", "JavaScript"), ("mjs", "JavaScript"), ("cjs", "JavaScript"), ("jsx", "JSX"),
    ("ts", "TypeScript"), ("typescript", "TypeScript"), ("mts", "TypeScript"), ("cts", "TypeScript"), ("tsx", "TSX"),
    ("json", "JSON"), ("jsonc", "JSONC"), ("json5", "JSON5"), ("yaml", "YAML"), ("yml", "YAML"), ("toml", "TOML"), ("ini", "INI"), ("xml", "XML"), ("html", "HTML"), ("css", "CSS"), ("scss", "SCSS"), ("less", "Less"), ("sql", "SQL"),
    ("py", "Python"), ("python", "Python"), ("rs", "Rust"), ("rust", "Rust"), ("go", "Go"), ("golang", "Go"), ("rb", "Ruby"), ("ruby", "Ruby"), ("lua", "Lua"), ("php", "PHP"), ("nix", "Nix"),
    ("c", "C"), ("cpp", "C++"), ("c++", "C++"), ("cs", "C#"), ("csharp", "C#"), ("c#", "C#"), ("java", "Java"), ("kt", "Kotlin"), ("kotlin", "Kotlin"), ("swift", "Swift"), ("scala", "Scala"), ("dart", "Dart"), ("zig", "Zig"),
    ("md", "Markdown"), ("markdown", "Markdown"), ("diff", "Diff"), ("dockerfile", "Dockerfile"), ("makefile", "Makefile"), ("graphql", "GraphQL"),
];

/// What the block's header calls its language: a known one in its usual casing, anything else as written.
pub fn language_label(lang: Option<&str>) -> Option<String> {
    let name = crate::strings::trim_js(lang?);
    if name.is_empty() { return None; }
    let lower = name.to_ascii_lowercase();
    Some(LABELS.iter().find(|(key, _)| *key == lower).map_or_else(|| name.into(), |(_, label)| (*label).into()))
}

/// Fence names that are not an extension highlight.ts knows.
fn fence_ext(name: &str) -> Option<&'static str> {
    Some(match name {
        "javascript" => "js", "typescript" => "ts", "python" => "py", "rust" => "rs", "ruby" => "rb", "golang" => "go", "shell" | "shellscript" | "console" | "terminal" => "sh",
        "c++" => "cpp", "c#" | "csharp" => "cs", "kotlin" => "kt", "markdown" => "md", "postgres" | "postgresql" | "mysql" | "sqlite" => "sql",
        _ => return None,
    })
}

/// True for a fence tagged mermaid: any case, and the fence's own padding is not part of the
/// word (`src/web/mermaid.ts`'s `isMermaidFence`).
pub fn is_mermaid_fence(lang: Option<&str>) -> bool {
    lang.is_some_and(|lang| lang.trim().eq_ignore_ascii_case("mermaid"))
}

/// The highlight.ts language for a fence's name, or null when it has none.
pub fn highlight_language(lang: Option<&str>) -> Option<&'static str> {
    let name = crate::strings::trim_js(lang?).to_ascii_lowercase();
    if name.is_empty() { return None; }
    let ext = fence_ext(&name).unwrap_or(&name);
    language_of(&format!("x.{ext}"))
}

/// A block past either bound is drawn plain and without numbers.
pub const MAX_RICH_LINES: usize = 2000;
/// At most this many UTF-16 code units get rich highlighting (the web's `code.length`).
pub const MAX_RICH_BYTES: usize = 100_000;

/// Whether a block is small enough for colours and line numbers.
pub fn rich_block(code: &str) -> bool {
    code.encode_utf16().count() <= MAX_RICH_BYTES && code.strip_suffix('\n').unwrap_or(code).split('\n').count() <= MAX_RICH_LINES
}

/// A block this long (in lines) gets a gutter of line numbers.
pub const NUMBERED_FROM: usize = 6;

/// The gutter's width in digits for a block of `count` lines.
pub fn gutter_digits(count: usize) -> usize { count.max(1).to_string().len() }

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cases_a_known_language_and_leaves_another_as_written() {
        for (fence, label) in [("typescript", "TypeScript"), ("TS", "TypeScript"), ("tsx", "TSX"), ("json", "JSON"), ("yml", "YAML"), ("c++", "C++"), ("py", "Python"), ("bash", "bash"), ("zsh", "zsh"), ("gleam", "gleam")] { assert_eq!(language_label(Some(fence)).as_deref(), Some(label)); }
        for fence in [None, Some(""), Some("  ")] { assert_eq!(language_label(fence), None); }
    }

    #[test]
    fn spots_a_mermaid_fence_whatever_its_case_or_padding() {
        for fence in [Some("mermaid"), Some("Mermaid"), Some("  MERMAID ")] { assert!(is_mermaid_fence(fence)); }
        for fence in [None, Some(""), Some("mermaid2"), Some("js")] { assert!(!is_mermaid_fence(fence)); }
    }

    #[test]
    fn maps_fence_names_to_the_highlighter() {
        for (fence, language) in [("typescript", "js"), ("ts", "js"), ("python", "py"), ("Rust", "rs"), ("shell", "sh"), ("console", "sh"), ("bash", "sh"), ("c++", "c"), ("postgresql", "sql"), ("yaml", "yaml")] { assert_eq!(highlight_language(Some(fence)), Some(language)); }
        for fence in ["gleam", "diff", "text"] { assert_eq!(highlight_language(Some(fence)), None); }
        assert_eq!(highlight_language(None), None);
    }

    #[test]
    fn syntax_tokens_keep_every_whitespace_byte_and_the_web_kinds() {
        use crate::highlight::{highlight_lines, TokenKind};
        let js = "const answer: Answer = \"forty\" + 2;  // why";
        let lines = highlight_lines(js, Some("js"));
        assert_eq!(lines.len(), 1);
        assert_eq!(lines[0].iter().map(|t| t.text.as_str()).collect::<String>(), js);
        for (kind, text) in [(TokenKind::Keyword, "const"), (TokenKind::Type, "Answer"), (TokenKind::String, "\"forty\""), (TokenKind::Number, "2"), (TokenKind::Comment, "// why")] {
            assert!(lines[0].iter().any(|t| t.kind == kind && t.text == text), "{text:?} is {kind:?}");
        }
        let spaced = "const two  =  1;\treturn two; //  end";
        assert_eq!(highlight_lines(spaced, Some("js"))[0].iter().map(|t| t.text.as_str()).collect::<String>(), spaced);
        let sh = "if [ -f \"$HOME/.bashrc\" ]; then echo 'ok'; fi # note";
        let lines = highlight_lines(sh, Some("sh"));
        assert_eq!(lines[0].iter().map(|t| t.text.as_str()).collect::<String>(), sh);
        for (kind, text) in [(TokenKind::Keyword, "if"), (TokenKind::String, "\"$HOME/.bashrc\""), (TokenKind::String, "'ok'"), (TokenKind::Comment, "# note")] {
            assert!(lines[0].iter().any(|t| t.kind == kind && t.text == text), "{text:?} is {kind:?}");
        }
    }

    #[test]
    fn bounds_rich_blocks_and_the_gutter() {
        assert!(rich_block(&"a\n".repeat(MAX_RICH_LINES)));
        assert!(!rich_block(&"a\n".repeat(MAX_RICH_LINES + 1)));
        assert!(rich_block(&"x".repeat(MAX_RICH_BYTES)));
        assert!(!rich_block(&"x".repeat(MAX_RICH_BYTES + 1)));
        assert_eq!(NUMBERED_FROM, 6);
        for (count, digits) in [(6, 1), (9, 1), (10, 2), (2000, 4), (0, 1)] { assert_eq!(gutter_digits(count), digits); }
    }

    #[test]
    fn only_one_line_shell_blocks_are_runnable() {
        assert_eq!(runnable(Some("BASH"), " $ npm test"), Some(Runnable { shell: RunShell::Bash, command: "npm test".into() }));
        assert_eq!(runnable(Some("shellscript"), "echo yes"), Some(Runnable { shell: RunShell::Sh, command: "echo yes".into() }));
        assert_eq!(runnable(Some("zsh"), "echo yes"), Some(Runnable { shell: RunShell::Zsh, command: "echo yes".into() }));
        assert_eq!(runnable(Some("fish"), "echo yes"), Some(Runnable { shell: RunShell::Fish, command: "echo yes".into() }));
        for (lang, code) in [(Some("bash"), ""), (Some("sh"), " \n"), (Some("sh"), "echo a\necho b"), (Some("python"), "print(1)"), (None, "echo yes")] { assert_eq!(runnable(lang, code), None); }
    }
}
