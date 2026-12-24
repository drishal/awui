//! Keyword search over the memory book (pi-book's search.ts, BM25 only for
//! this phase): chunking, bullet units, tokenization, stemming, and ranking.
//! Embeddings and reciprocal-rank fusion come later; the status route says
//! embeddings are off so no caller waits on a vector cache that is not built.
use super::book::Section;
use super::privacy::looks_secret;

pub const CHUNK_CHARS: usize = 1400;
const RRF_K: usize = 60;

#[derive(Debug, Clone, PartialEq)]
pub struct Chunk {
    pub key: String,
    pub section: Section,
    pub text: String,
    pub line: Option<usize>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Hit {
    pub chunk: Chunk,
    pub score: f64,
    pub bm25: Option<usize>,
}

pub fn chunk_sections(sections: &[Section]) -> Vec<Chunk> {
    let mut out = Vec::new();
    for s in sections {
        let mut lines = s.text.split('\n');
        let head = lines.next().unwrap_or("");
        let mut buf: Vec<String> = Vec::new();
        let mut size = head.chars().count();
        let mut n = 0usize;
        let mut flush = |buf: &mut Vec<String>, n: &mut usize, size: &mut usize| {
            if buf.is_empty() {
                return;
            }
            out.push(Chunk { key: format!("{}~{}", s.id, *n), section: s.clone(), text: [head.to_string(), buf.join("\n")].join("\n"), line: None });
            *n += 1;
            buf.clear();
            *size = head.chars().count();
        };
        for line in lines {
            if line.trim().is_empty() {
                continue;
            }
            let piece = if line.chars().count() > CHUNK_CHARS { format!("{}…", line.chars().take(CHUNK_CHARS).collect::<String>()) } else { line.to_string() };
            if size + piece.chars().count() + 1 > CHUNK_CHARS {
                flush(&mut buf, &mut n, &mut size);
            }
            size += piece.chars().count() + 1;
            buf.push(piece);
        }
        flush(&mut buf, &mut n, &mut size);
    }
    out
}

pub fn bullet_units(sections: &[Section]) -> Vec<Chunk> {
    let mut out = Vec::new();
    for s in sections {
        let mut lines = s.text.split('\n');
        let head = lines.next().unwrap_or("");
        let rest: Vec<&str> = lines.filter(|l| !l.trim().is_empty()).collect();
        for (i, line) in rest.iter().enumerate() {
            let piece = if line.chars().count() > CHUNK_CHARS { format!("{}…", line.chars().take(CHUNK_CHARS).collect::<String>()) } else { line.to_string() };
            out.push(Chunk { key: format!("{}~b{}", s.id, i), section: s.clone(), text: format!("{head}\n{piece}"), line: Some(i) });
        }
    }
    out
}

pub fn section_lines(s: &Section) -> Vec<String> {
    s.text.split('\n').skip(1).filter(|l| !l.trim().is_empty()).map(str::to_string).collect()
}

const STOP: &[&str] = &[
    "a", "an", "and", "are", "as", "at", "be", "but", "by", "for", "from", "has", "have", "i", "if", "in", "is", "it", "its", "me", "my", "of", "on", "or", "our", "so", "that", "the", "their", "them", "then",
    "there", "these", "they", "this", "to", "was", "we", "were", "what", "when", "where", "which", "who", "why", "will", "with", "you", "your", "do", "does", "did", "how", "can", "not", "no",
];

/// Light suffix stripping so "commits", "committed" and "committing" meet "commit".
pub fn stem(t: &str) -> String {
    let count = t.chars().count();
    if count <= 4 || t.chars().any(|c| c.is_ascii_digit()) {
        return t.to_string();
    }
    if t.ends_with("ies") {
        return format!("{}y", &t[..t.len() - 3]);
    }
    if t.ends_with("sses") {
        return t[..t.len() - 2].to_string();
    }
    if t.ends_with("ing") && count > 6 {
        let base = &t[..t.len() - 3];
        return dedupe_last(base);
    }
    if t.ends_with("ed") && count > 5 {
        let base = &t[..t.len() - 2];
        return dedupe_last(base);
    }
    if t.ends_with('s') && !(t.ends_with("ss") || t.ends_with("us") || t.ends_with("is")) {
        return t[..t.len() - 1].to_string();
    }
    t.to_string()
}

fn dedupe_last(text: &str) -> String {
    let mut chars: Vec<char> = text.chars().collect();
    if chars.len() >= 2 && chars[chars.len() - 1] == chars[chars.len() - 2] {
        chars.pop();
    }
    chars.into_iter().collect()
}

pub fn tokenize(text: &str) -> Vec<String> {
    // Lowercase, blank the date prefix, split on non-word runs (keeping _.+#-), trim those at the edges,
    // drop short/stop words, and stem — the TS regex is /[^\p{L}\p{N}_.+#-]+/u.
    let lowered = text.to_lowercase();
    let stripped = strip_date_prefix(&lowered);
    let mut tokens = Vec::new();
    let mut current = String::new();
    let push = |current: &mut String, tokens: &mut Vec<String>| {
        if current.is_empty() {
            return;
        }
        let trimmed = current.trim_matches(|c| matches!(c, '.' | '-' | '+' | '#')).to_string();
        current.clear();
        let len = trimmed.chars().count();
        if len > 1 && !STOP.contains(&trimmed.as_str()) {
            tokens.push(stem(&trimmed));
        }
    };
    for c in stripped.chars() {
        if c.is_alphanumeric() || matches!(c, '_' | '.' | '+' | '#' | '-') {
            current.push(c);
        } else {
            push(&mut current, &mut tokens);
        }
    }
    push(&mut current, &mut tokens);
    tokens
}

/// Replace every `YYYY-MM-DD · ` with one space, as the TS replace does before splitting.
fn strip_date_prefix(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = String::new();
    let mut i = 0;
    while i < bytes.len() {
        if i + 15 <= bytes.len()
            && bytes[i..i + 4].iter().all(u8::is_ascii_digit)
            && bytes[i + 4] == b'-'
            && bytes[i + 5..i + 7].iter().all(u8::is_ascii_digit)
            && bytes[i + 7] == b'-'
            && bytes[i + 8..i + 10].iter().all(u8::is_ascii_digit)
            && text[i + 10..].starts_with(" · ")
        {
            out.push(' ');
            i += 10 + " · ".len();
        } else {
            let ch = text[i..].chars().next().unwrap();
            out.push(ch);
            i += ch.len_utf8();
        }
    }
    out
}

pub fn bm25_rank(chunks: &[Chunk], query: &str, k1: f64, b: f64) -> Vec<(usize, f64)> {
    let mut q: Vec<String> = Vec::new();
    for t in tokenize(query) {
        if !q.contains(&t) {
            q.push(t);
        }
    }
    if q.is_empty() || chunks.is_empty() {
        return Vec::new();
    }
    let docs: Vec<Vec<String>> = chunks.iter().map(|c| tokenize(&c.text)).collect();
    let total: f64 = docs.iter().map(|d| d.len() as f64).sum();
    let avg = if total == 0.0 { 1.0 } else { total / docs.len() as f64 };
    let mut df: std::collections::HashMap<String, usize> = std::collections::HashMap::new();
    for d in &docs {
        let mut seen = std::collections::HashSet::new();
        for t in d {
            if seen.insert(t.clone()) {
                *df.entry(t.clone()).or_insert(0) += 1;
            }
        }
    }
    let n_docs = docs.len() as f64;
    let mut scored = Vec::new();
    for (i, d) in docs.iter().enumerate() {
        let mut tf: std::collections::HashMap<&str, usize> = std::collections::HashMap::new();
        for t in d {
            *tf.entry(t.as_str()).or_insert(0) += 1;
        }
        let mut score = 0.0;
        for t in &q {
            let Some(&f) = tf.get(t.as_str()) else { continue };
            let n = *df.get(t).unwrap_or(&0) as f64;
            let idf = (1.0 + (n_docs - n + 0.5) / (n + 0.5)).ln();
            let f = f as f64;
            score += idf * ((f * (k1 + 1.0)) / (f + k1 * (1.0 - b + (b * d.len() as f64) / avg)));
        }
        if score > 0.0 {
            scored.push((i, score));
        }
    }
    scored.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));
    scored
}

/// BM25-only index over chunks; skips secret-shaped queries and chunks.
pub struct KeywordIndex;
impl KeywordIndex {
    pub fn search(&self, chunks: &[Chunk], query: &str, k: usize) -> Vec<Hit> {
        if looks_secret(query) {
            return Vec::new();
        }
        let visible: Vec<Chunk> = chunks.iter().filter(|c| !looks_secret(&c.text)).cloned().collect();
        let lexical = bm25_rank(&visible, query, 1.2, 0.75);
        let depth = std::cmp::max(k * 4, 40);
        lexical
            .iter()
            .take(depth)
            .enumerate()
            .map(|(rank, (i, _))| Hit { chunk: visible[*i].clone(), score: 1.0 / (RRF_K + rank + 1) as f64, bm25: Some(rank + 1) })
            .take(k)
            .collect()
    }
}
