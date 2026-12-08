//! Syntax colours for the file viewer, without a dependency: a small tokenizer for comments, strings,
//! numbers, keywords, and literals, with a block comment or multi-line string carried to the next line.
//! It colours; it does not parse, so an odd construct reads as plain text rather than wrong. UTF-16 offsets
//! keep JavaScript's scanner positions, including a non-ASCII character before a word.

use serde::{Deserialize, Serialize};

/// A coloured run's role.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TokenKind { Plain, Comment, String, Number, Keyword, Literal, Type, Key, Heading }

/// One coloured run on a line.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Token { pub kind: TokenKind, pub text: String }

#[derive(Clone, Copy, PartialEq)]
enum KeyStyle { Yaml, Toml }
#[derive(Clone)]
struct Lang {
    line: &'static [&'static str],
    block: &'static [(&'static str, &'static str)],
    quotes: &'static [&'static str],
    multi: &'static [&'static str],
    keywords: &'static str,
    literals: &'static str,
    types: bool,
    keys: Option<KeyStyle>,
    markdown: bool,
    dash: bool,
}
impl Lang {
    const fn new(line: &'static [&'static str], block: &'static [(&'static str, &'static str)], quotes: &'static [&'static str], multi: &'static [&'static str], keywords: &'static str, literals: &'static str, types: bool, keys: Option<KeyStyle>, markdown: bool, dash: bool) -> Self { Self { line, block, quotes, multi, keywords, literals, types, keys, markdown, dash } }
}

const COMMON: &str = "true false null undefined None True False nil NaN Infinity";
const C_LIKE: Lang = Lang::new(&["//"], &[("/*", "*/")], &["\"", "'"], &[], "", COMMON, true, None, false, false);
const LANGS: &[(&str, Lang)] = &[
    ("js", Lang { multi: &["`"], keywords: "abstract as async await break case catch class const continue debugger declare default delete do else enum export extends finally for from function get if implements import in infer instanceof interface is keyof let namespace new of private protected public readonly return satisfies set static super switch this throw try type typeof var void while with yield", ..C_LIKE }),
    ("json", Lang::new(&[], &[], &["\""], &[], "", COMMON, false, None, false, false)),
    ("py", Lang::new(&["#"], &[], &["\"", "'"], &["\"\"\"", "'''"], "and as assert async await break class continue def del elif else except finally for from global if import in is lambda match case nonlocal not or pass raise return try while with yield self", COMMON, true, None, false, false)),
    ("rs", Lang { keywords: "as async await break const continue crate dyn else enum extern fn for if impl in let loop match mod move mut pub ref return self Self static struct super trait type unsafe use where while", ..C_LIKE }),
    ("go", Lang { multi: &["`"], keywords: "break case chan const continue default defer else fallthrough for func go goto if import interface map package range return select struct switch type var", ..C_LIKE }),
    ("c", Lang { keywords: "auto break case char class const constexpr continue default delete do double else enum explicit extern float for friend goto if inline int long namespace new operator private protected public register return short signed sizeof static struct switch template this throw try typedef typename union unsigned using virtual void volatile while final override package import extends implements interface fun val var when object companion data sealed func guard let struct protocol extension", ..C_LIKE }),
    ("sh", Lang::new(&["#"], &[], &["\"", "'"], &[], "if then else elif fi case esac for while until do done in function select time return exit local export readonly declare set unset source alias eval exec shift trap", COMMON, false, None, false, true)),
    ("nix", Lang::new(&["#"], &[("/*", "*/")], &["\""], &["''"], "let in with rec inherit if then else assert import or", COMMON, false, None, false, true)),
    ("yaml", Lang::new(&["#"], &[], &["\"", "'"], &[], "", "true false null yes no on off ~", false, Some(KeyStyle::Yaml), false, true)),
    ("toml", Lang::new(&["#"], &[], &["\"", "'"], &["\"\"\"", "'''"], "", COMMON, false, Some(KeyStyle::Toml), false, false)),
    ("css", Lang::new(&[], &[("/*", "*/")], &["\"", "'"], &[], "important media import supports keyframes font-face from to", "", false, None, false, true)),
    ("html", Lang::new(&[], &[("<!--", "-->")], &["\"", "'"], &[], "", "", false, None, false, true)),
    ("sql", Lang::new(&["--"], &[("/*", "*/")], &["'", "\""], &[], "select from where insert into values update set delete create table index view drop alter add column primary key foreign references join left right inner outer on group by order having limit offset as and or not in is like between distinct union all case when then else end with returning", "true false null", false, None, false, false)),
    ("lua", Lang::new(&["--"], &[("--[[", "]]")], &["\"", "'"], &[], "and break do else elseif end for function goto if in local not or repeat return then until while", "true false nil", false, None, false, false)),
    ("rb", Lang::new(&["#"], &[], &["\"", "'"], &[], "alias and begin break case class def defined do else elsif end ensure for if in module next not or redo rescue retry return self super then undef unless until when while yield require", "true false nil", true, None, false, false)),
    ("md", Lang::new(&[], &[], &[], &[], "", "", false, None, true, false)),
];

const EXTS: &[(&str, &str)] = &[
    ("ts", "js"), ("tsx", "js"), ("js", "js"), ("jsx", "js"), ("mjs", "js"), ("cjs", "js"), ("mts", "js"), ("cts", "js"),
    ("json", "json"), ("jsonc", "js"), ("json5", "js"), ("lock", "json"), ("py", "py"), ("pyi", "py"), ("rs", "rs"), ("go", "go"),
    ("c", "c"), ("h", "c"), ("cc", "c"), ("cpp", "c"), ("hpp", "c"), ("cxx", "c"), ("java", "c"), ("kt", "c"), ("kts", "c"), ("swift", "c"), ("cs", "c"), ("scala", "c"), ("dart", "c"), ("zig", "c"),
    ("sh", "sh"), ("bash", "sh"), ("zsh", "sh"), ("fish", "sh"), ("envrc", "sh"), ("nix", "nix"), ("yml", "yaml"), ("yaml", "yaml"),
    ("toml", "toml"), ("ini", "toml"), ("conf", "toml"), ("cfg", "toml"), ("css", "css"), ("scss", "css"), ("less", "css"),
    ("html", "html"), ("htm", "html"), ("xml", "html"), ("svg", "html"), ("vue", "html"), ("svelte", "html"), ("sql", "sql"), ("lua", "lua"), ("rb", "rb"),
    ("md", "md"), ("markdown", "md"), ("mdx", "md"),
];

/// The language a path's name or extension says, for its colours; null for plain text.
pub fn language_of(file: &str) -> Option<&'static str> {
    let name = file.rsplit('/').next().unwrap_or(file);
    if let Some(lang) = match name { "Makefile" | "Dockerfile" | "Justfile" | ".bashrc" | ".zshrc" => Some("sh"), "flake.lock" => Some("json"), _ => None } { return Some(lang); }
    let extension = name.rsplit_once('.').map(|(_, ext)| ext.to_ascii_lowercase())?;
    EXTS.iter().find(|(ext, _)| *ext == extension).map(|(_, lang)| *lang)
}

fn lang_of(lang: Option<&str>) -> Option<&'static Lang> { lang.and_then(|name| LANGS.iter().find(|(key, _)| *key == name).map(|(_, lang)| lang)) }

/// Where a string opened with `quote` closes in `line` from `from`, past its closing quote;
/// `None` when it does not. Backslashes skip the next UTF-16 unit, except for Nix's `''`.
fn close_of(line: &[u16], from: usize, quote: &str) -> Option<usize> {
    let quote = utf16(quote);
    let mut i = from;
    while i < line.len() {
        if line[i] == u16::from(b'\\') && quote != utf16("''") { i += 2; continue; }
        if starts_with_ref(line, i, &quote) { return Some(i + quote.len()); }
        i += 1;
    }
    None
}

/// Each line of `text` as coloured tokens, in `lang` (languageOf's name), with scanner state carried across lines.
pub fn highlight_lines(text: &str, lang: Option<&str>) -> Vec<Vec<Token>> {
    let Some(spec) = lang_of(lang) else { return text.split('\n').map(|line| vec![Token::plain(line)]).collect() };
    let mut open: Option<(TokenKind, &'static str)> = None;
    let mut fence = false;
    text.split('\n').map(|line| {
        let line = utf16(line);
        let mut out = Vec::new();
        if spec.markdown {
            if count_ws(&line) <= line.len() && (starts_with_at(&line, count_ws(&line), "```") || starts_with_at(&line, count_ws(&line), "~~~")) {
                fence = !fence;
                push(&mut out, TokenKind::Comment, &line);
            } else if fence { push(&mut out, TokenKind::String, &line); }
            else if heading(&line) { push(&mut out, TokenKind::Heading, &line); }
            else { markdown_inline(&line, &mut out); }
            return if out.is_empty() { vec![Token::plain("")] } else { out };
        }
        let mut i = 0;
        if let Some(keys) = spec.keys.filter(|_| open.is_none()) {
            if let Some((plain1, key, plain2, end)) = key_at_start(&line, keys) {
                push(&mut out, TokenKind::Plain, &plain1);
                push(&mut out, TokenKind::Key, &key);
                push(&mut out, TokenKind::Plain, &plain2);
                i = end;
            }
        }
        while i < line.len() {
            let previous_i = i;
            if let Some((kind, close)) = open {
                let close = close_of_kind(&line, i, kind, close);
                let stop = close.unwrap_or(line.len());
                push(&mut out, kind, &line[i..stop]);
                i = stop;
                if close.is_some() { open = None; }
                continue;
            }
            if spec.line.iter().any(|comment| starts_with(&line, i, utf16(comment))) && !(spec.keys == Some(KeyStyle::Yaml) && i > 0 && line[i - 1] != u16::from(b' ')) {
                push(&mut out, TokenKind::Comment, &line[i..]);
                // Do not `break`: this loop is inside `text.split(...).map`, so that would restart the
                // closure for this line, not escape the outer `while`. Move the cursor past the line instead.
                i = line.len();
                continue;
            }
            let block = if starts_with_at(&line, i, "/*") && spec.block.iter().any(|(start, _)| *start == "/*") { Some(("/*", "*/")) }
                else if starts_with_at(&line, i, "<!--") && spec.block.iter().any(|(start, _)| *start == "<!--") { Some(("<!--", "-->")) }
                else if starts_with_at(&line, i, "--[[") && spec.block.iter().any(|(start, _)| *start == "--[[") { Some(("--[[", "]]")) }
                else { None };
            if let Some((start, end)) = block {
                push(&mut out, TokenKind::Comment, &line[i..i + utf16(start).len()]);
                i += utf16(start).len();
                open = Some((TokenKind::Comment, end));
                continue;
            }
            let multi = if starts_with_at(&line, i, "`") && spec.multi.contains(&"`") { Some("`") }
                else if starts_with_at(&line, i, "\"\"\"") && spec.multi.contains(&"\"\"\"") { Some("\"\"\"") }
                else if starts_with_at(&line, i, "'''") && spec.multi.contains(&"'''") { Some("'''") }
                else if starts_with_at(&line, i, "''") && spec.multi.contains(&"''") { Some("''") }
                else { None };
            if let Some(quote) = multi {
                push(&mut out, TokenKind::String, &line[i..i + utf16(quote).len()]);
                i += utf16(quote).len();
                open = Some((TokenKind::String, quote));
                continue;
            }
            if let Some(quote) = spec.quotes.iter().find(|quote| starts_with(&line, i, utf16(quote))) {
                // A shell or a prose apostrophe is not a string; elsewhere a quote opens one.
                let prose = *quote == "'" && i > 0 && word_ascii(line[i - 1]) && lang != Some("sh");
                if !prose {
                    let stop = close_of(&line, i + 1, quote).unwrap_or(line.len());
                    push(&mut out, TokenKind::String, &line[i..stop]);
                    i = stop;
                    continue;
                }
            }
            let before = if i > 0 { line[i - 1] } else { 0 };
            if i == 0 || !(word_ascii(before) || before == u16::from(b'$') || before == u16::from(b'.')) {
                if let Some(number) = number_at(&line[i..]) {
                    push(&mut out, TokenKind::Number, &line[i..i + number]);
                    i += number;
                    continue;
                }
                if let Some(word_len) = word_at(&line[i..], spec.dash) {
                    let word = String::from_utf16_lossy(&line[i..i + word_len]);
                    let kind = if has_word(spec.keywords, &word) { TokenKind::Keyword }
                        else if has_word(spec.literals, &word) { TokenKind::Literal }
                        else if spec.types && is_type(&line[i..i + word_len]) { TokenKind::Type }
                        else { TokenKind::Plain };
                    push(&mut out, kind, &line[i..i + word_len]);
                    i += word_len;
                    continue;
                }
            }
            push(&mut out, TokenKind::Plain, &line[i..i + 1]);
            i += 1;
            assert!(i > previous_i, "no lexer progress at {} in {:?} for {:?}", i, String::from_utf16_lossy(&line), lang);
        }
        if out.is_empty() { vec![Token::plain("")] } else { out }
    }).collect()
}

impl Token {
    fn plain(text: &str) -> Self { Self { kind: TokenKind::Plain, text: text.into() } }
}

fn utf16(text: &str) -> Vec<u16> { text.encode_utf16().collect() }
fn utf16_slice(text: &[u16], from: usize, to: usize) -> String { String::from_utf16_lossy(&text[from..to]) }
fn starts_with(text: &[u16], at: usize, other: Vec<u16>) -> bool { text.get(at..at + other.len()) == Some(other.as_slice()) }
fn starts_with_ref(text: &[u16], at: usize, other: &[u16]) -> bool { text.get(at..at + other.len()) == Some(other) }
fn starts_with_at(text: &[u16], at: usize, other: &str) -> bool { starts_with(text, at, utf16(other)) }
fn push(out: &mut Vec<Token>, kind: TokenKind, text: &[u16]) {
    if text.is_empty() { return; }
    if let Some(last) = out.last_mut().filter(|last| last.kind == kind) { last.text.push_str(&utf16_slice(text, 0, text.len())); }
    else { out.push(Token { kind, text: utf16_slice(text, 0, text.len()) }); }
}
fn close_of_kind(line: &[u16], i: usize, kind: TokenKind, close: &str) -> Option<usize> {
    match kind { TokenKind::String => close_of(line, i, close), TokenKind::Comment => find_at(line, i, &utf16(close)).map(|at| at + utf16(close).len()), _ => None }
}
fn find_at(text: &[u16], from: usize, needle: &[u16]) -> Option<usize> { (from..text.len()).find(|at| text.get(*at..*at + needle.len()) == Some(needle)) }
fn has_word(words: &str, word: &str) -> bool { !word.is_empty() && words.split_ascii_whitespace().any(|known| known == word) }
fn word_ascii(c: u16) -> bool { c <= 127 && ((c as u8).is_ascii_alphanumeric() || c == u16::from(b'_')) }
fn digit(c: &u16) -> bool { *c <= 127 && (*c as u8).is_ascii_digit() }
fn hex(c: &u16) -> bool { *c <= 127 && (*c as u8).is_ascii_hexdigit() }
fn is_type(word: &[u16]) -> bool { word.len() > 1 && char::from_u32(u32::from(word[0])).is_some_and(|c| c.is_ascii_uppercase()) && char::from_u32(u32::from(word[1])).is_some_and(|c| c.is_ascii_lowercase() || c.is_ascii_digit()) }
fn number_at(text: &[u16]) -> Option<usize> {
    if text.first() == Some(&u16::from(b'0')) && matches!(text.get(1), Some(c) if *c == u16::from(b'x') || *c == u16::from(b'X')) {
        let end = (2..text.len()).take_while(|at| hex(&text[*at]) || text[*at] == u16::from(b'_')).last().map_or(2, |at| at + 1);
        if end > 2 { return Some(end); }
    }
    if text.first() == Some(&u16::from(b'0')) && matches!(text.get(1), Some(c) if *c == u16::from(b'b') || *c == u16::from(b'B')) {
        let end = (2..text.len()).take_while(|at| matches!(text[*at], c if c == u16::from(b'0') || c == u16::from(b'1') || c == u16::from(b'_'))).last().map_or(2, |at| at + 1);
        if end > 2 { return Some(end); }
    }
    if !text.first().is_some_and(digit) { return None; }
    let mut i = 0;
    while text.get(i).is_some_and(|c| digit(c) || *c == u16::from(b'_')) { i += 1; }
    if text.get(i) == Some(&u16::from(b'.')) && text.get(i + 1).is_some_and(digit) {
        i += 1;
        while text.get(i).is_some_and(|c| digit(c) || *c == u16::from(b'_')) { i += 1; }
    }
    if matches!(text.get(i), Some(c) if *c == u16::from(b'e') || *c == u16::from(b'E')) {
        let sign = usize::from(matches!(text.get(i + 1), Some(c) if *c == u16::from(b'+') || *c == u16::from(b'-')));
        let start = i + 1 + sign;
        let end = (start..text.len()).take_while(|at| digit(&text[*at])).last().map_or(start, |at| at + 1);
        if end > start { i = end; }
    }
    Some(i)
}
fn word_at(text: &[u16], dash: bool) -> Option<usize> {
    let first = *text.first()?;
    if !(word_ascii(first) || matches!(first, c if c == u16::from(b'$') || c == u16::from(b'@') || (dash && c == u16::from(b'-')))) { return None; }
    let mut end = 0;
    while text.get(end).is_some_and(|c| word_ascii(*c) || *c == u16::from(b'$') || (dash && *c == u16::from(b'-'))) { end += 1; }
    (end > 0).then_some(end)
}

fn count_ws(text: &[u16]) -> usize { text.iter().take_while(|c| char::from_u32(u32::from(**c)).is_some_and(|c| c.is_whitespace())).count() }
fn heading(text: &[u16]) -> bool {
    let marks = text.iter().take_while(|c| **c == u16::from(b'#')).count();
    (1..=6).contains(&marks) && text.get(marks).is_some_and(|c| char::from_u32(u32::from(*c)).is_some_and(|c| c.is_whitespace()))
}
fn markdown_inline(text: &[u16], out: &mut Vec<Token>) {
    let mut at = 0;
    while let Some(tick) = text[at..].iter().position(|c| *c == u16::from(b'`')) {
        let start = at + tick;
        let Some(close) = text[start + 1..].iter().position(|c| *c == u16::from(b'`')) else { break };
        let end = start + 1 + close;
        push(out, TokenKind::Plain, &text[at..start]);
        push(out, TokenKind::String, &text[start..=end]);
        at = end + 1;
    }
    push(out, TokenKind::Plain, &text[at..]);
}

fn key_at_start(text: &[u16], style: KeyStyle) -> Option<(Vec<u16>, Vec<u16>, Vec<u16>, usize)> {
    let mut i = 0;
    if style == KeyStyle::Yaml {
        let ws = count_ws(text);
        i = ws;
        if text.get(i) == Some(&u16::from(b'-')) { i += 1; }
        i += count_ws(&text[i..]);
    } else { i += count_ws(text); }
    let key_start = i;
    if matches!(text.get(i), Some(c) if *c == u16::from(b'"') || *c == u16::from(b'\'')) {
        let quote = text[i];
        i += 1;
        while text.get(i).is_some_and(|c| *c != quote) { i += 1; }
        if i >= text.len() { return None; }
        i += 1;
    } else {
        while text.get(i).is_some_and(|c| {
            if style == KeyStyle::Yaml { word_ascii(*c) || [u16::from(b'.'), u16::from(b'$'), u16::from(b'/'), u16::from(b'@'), u16::from(b'-')].contains(c) }
            else { word_ascii(*c) || *c == u16::from(b'.') || *c == u16::from(b'-') }
        }) { i += 1; }
    }
    if i == key_start { return None; }
    let key_end = i;
    let separator_start = i + count_ws(&text[i..]);
    let separator = if style == KeyStyle::Yaml { u16::from(b':') } else { u16::from(b'=') };
    if text.get(separator_start) != Some(&separator) { return None; }
    if style == KeyStyle::Yaml && text.get(separator_start + 1).is_some_and(|c| !char::from_u32(u32::from(*c)).is_some_and(|c| c.is_whitespace())) { return None; }
    let end = separator_start + 1;
    Some((text[..key_start].to_vec(), text[key_start..key_end].to_vec(), text[key_end..end].to_vec(), end))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn coloured(line: Option<&Vec<Token>>) -> Vec<String> { line.into_iter().flatten().filter(|token| token.kind != TokenKind::Plain).map(|token| format!("{}:{}", format!("{:?}", token.kind).to_lowercase(), token.text)).collect() }

    #[test]
    fn knows_a_language_by_its_extension_or_name() {
        assert_eq!(language_of("src/app.tsx"), Some("js"));
        assert_eq!(language_of("flake.nix"), Some("nix"));
        assert_eq!(language_of("Makefile"), Some("sh"));
        assert_eq!(language_of("notes/README.md"), Some("md"));
        assert_eq!(language_of("LICENSE"), None);
    }

    #[test]
    fn colours_keywords_strings_numbers_literals_types_and_comments() {
        let lines = highlight_lines("const answer: Answer = \"forty\" + 2 ?? null; // why", Some("js"));
        assert_eq!(coloured(lines.first()), ["keyword:const", "type:Answer", "string:\"forty\"", "number:2", "literal:null", "comment:// why"]);
    }

    #[test]
    fn carries_a_block_comment_and_template_string_across_lines() {
        let lines = highlight_lines("a /* one\ntwo */ b\nconst s = `x\ny` + 1", Some("js"));
        assert_eq!(coloured(lines.first()), ["comment:/* one"]);
        assert_eq!(coloured(lines.get(1)), ["comment:two */"]);
        assert_eq!(coloured(lines.get(2)), ["keyword:const", "string:`x"]);
        assert_eq!(coloured(lines.get(3)), ["string:y`", "number:1"]);
    }

    #[test]
    fn escaped_quotes_apostrophes_and_digits_do_not_start_a_new_token() {
        assert_eq!(coloured(highlight_lines("x = \"a\\\"b\" + c2", Some("py")).first()), ["string:\"a\\\"b\""]);
        assert_eq!(coloured(highlight_lines("# don't stop", Some("py")).first()), ["comment:# don't stop"]);
        assert!(coloured(highlight_lines("it's fine", Some("rb")).first()).is_empty());
    }

    #[test]
    fn marks_keys_headings_and_markdown_code() {
        assert_eq!(coloured(highlight_lines("  name: awui # the app", Some("yaml")).first()), ["key:name", "comment:# the app"]);
        assert_eq!(coloured(highlight_lines("- port: 4783", Some("yaml")).first()), ["key:port", "number:4783"]);
        assert_eq!(coloured(highlight_lines("version = \"1.2\"", Some("toml")).first()), ["key:version", "string:\"1.2\""]);
        let lines = highlight_lines("# Title\nrun `npm test`\n```\ncode\n```", Some("md"));
        let actual = lines.iter().map(|line| coloured(Some(line))).collect::<Vec<_>>();
        let expected = vec![vec!["heading:# Title".to_string()], vec!["string:`npm test`".to_string()], vec!["comment:```".to_string()], vec!["string:code".to_string()], vec!["comment:```".to_string()]];
        assert_eq!(actual, expected);
    }

    #[test]
    fn dash_words_and_unknown_languages_keep_the_web_shape() {
        assert_eq!(coloured(highlight_lines("count-1", Some("js")).first()), ["number:1"]);
        assert_eq!(coloured(highlight_lines("--no-color 1", Some("sh")).first()), ["number:1"]);
        assert_eq!(highlight_lines("a\nb", None), [[Token::plain("a")], [Token::plain("b")]]);
    }
}
