//! A pasted raw URL inside a user's message (`src/web/link-text.ts`). All text stays unchanged; only a valid HTTP(S)
//! destination gets an anchor. Closing sentence punctuation stays outside it. The local special-URL parser preserves
//! browser URL semantics (including UTF-16 indices), hosts, path normalization, and the relevant percent-encode sets;
//! no network access, HTML, Markdown, or external runtime is involved.

use crate::strings::{is_js_whitespace, utf16_len, utf16_slice};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LinkedUrl { pub href: String, pub tail: String }

fn url_whitespace(c: char) -> bool { c == '\t' || c == '\n' || c == '\r' }

fn encode_component(c: char, component: &str) -> String {
    let mut out = String::new();
    let extra = match component { "path" => "^`", "query" => " !\"#<>\\^`|", "fragment" => " \"<>`", "user" => "%/;=?", _ => "" };
    for b in c.to_string().into_bytes() {
        if b.is_ascii() && (b < 0x20 || b == 0x7f || extra.contains(b as char) || (component == "query" && b == b'\'')) { out.push_str(&format!("%{b:02X}")); }
        else if !b.is_ascii() { out.push_str(&format!("%{b:02X}")); }
        else { out.push(b as char); }
    }
    out
}

fn encode_text(text: &str, component: &str) -> String { text.chars().map(|c| encode_component(c, component)).collect() }

/// RFC 3492's variable-length integer, biased bootstring digits, and delimiter.
fn bootstring_punycode(domain: &str) -> Option<String> {
    let mut output = domain.chars().filter(char::is_ascii).map(|c| c.to_ascii_lowercase()).collect::<String>();
    let mut h = output.chars().count();
    let b = h;
    if b > 0 { output.push('-'); }
    let mut n = 128u64;
    let mut delta = 0u64;
    let mut bias = 72u64;
    while h < domain.chars().count() {
        let m = domain.chars().filter(|c| *c as u64 >= n).map(|c| c as u64).min()?;
        delta = delta.checked_add(m.checked_sub(n)?.checked_mul((h + 1) as u64)?)?;
        n = m;
        for c in domain.chars() {
            let code = c as u64;
            if code < n { delta = delta.checked_add(1)?; }
            if code == n {
                let mut q = delta;
                let mut k = 36u64;
                loop {
                    let t = if k <= bias { 1 } else if k >= bias + 26 { 26 } else { k - bias };
                    if q < t { break; }
                    let digit = (t + (q - t) % (36 - t)) as u8;
                    output.push(if digit < 26 { (b'a' + digit) as char } else { (b'0' + digit - 26) as char });
                    q = (q - t) / (36 - t);
                    k += 36;
                }
                output.push(if q < 26 { (b'a' + q as u8) as char } else { (b'0' + q as u8 - 26) as char });
                let adapt = |delta: u64, points: u64, first: bool| {
                    let mut d = if first { delta / 700 } else { delta / 2 };
                    d += d / points;
                    let mut k = 0;
                    while d > 455 { d /= 35; k += 36; }
                    k + 36 * d / (d + 38)
                };
                bias = adapt(delta, (h + 1) as u64, h == b);
                delta = 0;
                h += 1;
            }
        }
        delta = delta.checked_add(1)?;
        n += 1;
    }
    Some(output)
}

fn ipv4_host(domain: &str) -> Option<Option<String>> {
    let parts = domain.trim_end_matches('.').split('.').collect::<Vec<_>>();
    let numeric = parts.iter().all(|part| {
        let number = part.strip_prefix("0x").or_else(|| part.strip_prefix("0X")).unwrap_or(part);
        !number.is_empty() && if part.starts_with("0x") || part.starts_with("0X") { number.bytes().all(|b| b.is_ascii_hexdigit()) } else { number.bytes().all(|b| b.is_ascii_digit()) }
    });
    if !numeric || parts.is_empty() { return Some(None); }
    let mut numbers = Vec::new();
    for part in &parts {
        let number = if part.starts_with("0x") || part.starts_with("0X") { u64::from_str_radix(&part[2..], 16).ok() } else if part.len() > 1 && part.starts_with('0') { u64::from_str_radix(&part[1..], 8).ok() } else { part.parse::<u64>().ok() };
        let Some(number) = number else { return None };
        numbers.push(number);
    }
    let Some(last) = numbers.pop() else { return None };
    if last >= 256u64.pow((4 - numbers.len()) as u32) || numbers.iter().any(|part| *part >= 256) { return None; }
    let mut address = last;
    for (i, part) in numbers.into_iter().enumerate() { address += part * 256u64.pow((3 - i) as u32); }
    Some(Some(format!("{}.{}.{}.{}", address >> 24, (address >> 16) & 255, (address >> 8) & 255, address & 255)))
}

fn valid_ipv6(input: &str) -> bool {
    if input.is_empty() || input.contains(['%', '/', '?', '#']) { return false; }
    let halves = input.split("::").collect::<Vec<_>>();
    if halves.len() > 2 { return false; }
    let compressed = halves.len() == 2;
    let mut groups = 0usize;
    for (side, half) in halves.iter().enumerate() {
        if half.is_empty() { continue; }
        for part in half.split(':') {
            if part.is_empty() || part.len() > 4 || !part.bytes().all(|b| b.is_ascii_hexdigit()) { return false; }
            groups += 1;
        }
        if side == 0 && half.ends_with(':') { return false; }
    }
    let ipv4_tail = input.split(':').next_back().is_some_and(|tail| tail.contains('.'));
    if ipv4_tail {
        let Some(ip) = input.split(':').next_back() else { return false };
        if ip.split('.').count() != 4 || !ip.split('.').all(|p| !p.is_empty() && p.len() <= 3 && p.bytes().all(|b| b.is_ascii_digit()) && p.parse::<u8>().is_ok()) { return false; }
        groups += 1; // IPv4 occupies the final two 16-bit groups, but has no hexadecimal part of its own.
    }
    if compressed { groups < 8 } else { groups == 8 }
}

/// Hostname handling, including a numeric IPv4 host as opposed to a DNS-like name.
fn host(domain: &str) -> Option<String> {
    if domain.is_empty() || domain.starts_with('[') && !domain.ends_with(']') || domain.contains(is_js_whitespace) || domain.contains(['/', '\\', '?', '#']) { return None; }
    if domain.starts_with('[') && domain.ends_with(']') {
        let inner = &domain[1..domain.len() - 1];
        return valid_ipv6(inner).then(|| domain.to_ascii_lowercase());
    }
    let percent_decode = |input: &str| {
        let bytes = input.as_bytes();
        let mut out = Vec::new();
        let mut i = 0;
        while i < bytes.len() {
            if bytes[i] == b'%' && i + 2 < bytes.len() {
                let hex = input.get(i + 1..i + 3).and_then(|h| u8::from_str_radix(h, 16).ok());
                if let Some(b) = hex { out.push(b); i += 3; continue; }
            }
            out.push(bytes[i]); i += 1;
        }
        String::from_utf8_lossy(&out).into_owned()
    };
    let decoded = percent_decode(domain);
    if let Some(ip) = ipv4_host(&decoded)? { return Some(ip); }
    let mut out = Vec::new();
    for label in decoded.split('.') {
        if label.is_empty() { continue; }
        let ascii = if label.is_ascii() { label.to_ascii_lowercase() } else { format!("xn--{}", bootstring_punycode(label)?) };
        if ascii.len() > 63 || ascii.starts_with('-') || ascii.ends_with('-') || !ascii.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-') { return None; }
        out.push(ascii);
    }
    let result = out.join(".");
    if result.is_empty() || result.len() > 253 { return None; }
    let last = result.rsplit('.').next().unwrap_or("");
    if !last.is_empty() && last.bytes().all(|b| b.is_ascii_digit()) {
        // WHATWG rejects an out-of-range IPv4-like last part, rather than treating it as a name.
        if last.parse::<u32>().is_err() || last.parse::<u32>().is_ok_and(|n| n > 255) { return None; }
    }
    Some(result)
}

fn split_scheme(target: &str) -> Option<(String, &str)> {
    let (scheme, rest) = target.split_once(':')?;
    let mut chars = scheme.chars();
    if !chars.next().is_some_and(|c| c.is_ascii_alphabetic()) || !chars.all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.')) { return None; }
    let scheme = scheme.to_ascii_lowercase();
    (matches!(scheme.as_str(), "http" | "https")).then_some((scheme, rest))
}

fn segment_url_path(path: &str) -> String {
    let mut segments = Vec::new();
    let normalized = path.replace('\\', "/");
    for raw in normalized.split('/') {
        let lower = raw.to_ascii_lowercase();
        let single_dot = raw == "." || matches!(lower.as_str(), "%2e");
        let double_dot = raw == ".." || matches!(lower.as_str(), ".%2e" | "%2e." | "%2e%2e");
        if single_dot { if segments.last().is_none_or(|last: &&str| !last.is_empty()) { segments.push(""); } continue; }
        if double_dot { segments.pop(); if segments.last().is_none_or(|last: &&str| !last.is_empty()) { segments.push(""); } continue; }
        segments.push(raw);
    }
    if segments.is_empty() { segments.push(""); }
    format!("/{}", segments.join("/").get(1..).unwrap_or("").to_string())
}

/// Parse a special HTTP(S) URL in the form the browser serializes it.
fn parse_url(target: &str) -> Option<String> {
    // The URL standard trims C0/space at the ends and ignores embedded ASCII tab/newline.
    let mut clean = target.trim_matches(|c| c as u32 <= 0x20).to_string();
    clean.retain(|c| !url_whitespace(c));
    let (scheme, rest) = split_scheme(&clean)?;
    let rest = rest.strip_prefix("//").unwrap_or(rest);
    let authority_end = rest.find(['/', '\\', '?', '#']).unwrap_or(rest.len());
    let (authority, tail) = rest.split_at(authority_end);
    let host_start = authority.rfind('@').map_or(0, |at| at + 1);
    let host_port = &authority[host_start..];
    if host_port.is_empty() { return None; }
    let (raw_host, port) = if host_port.starts_with('[') {
        let close = host_port.find(']')?;
        let host = &host_port[..=close];
        let after = &host_port[close + 1..];
        if !after.is_empty() && !after.starts_with(':') { return None; }
        (host, after.strip_prefix(':').unwrap_or(""))
    } else if let Some((host, port)) = host_port.rsplit_once(':') { (host, port) } else { (host_port, "") };
    if !port.is_empty() && (!port.bytes().all(|b| b.is_ascii_digit()) || port.parse::<u32>().is_err()) { return None; }
    let hostname = host(raw_host)?;
    let default_port = if scheme == "http" { 80 } else { 443 };
    let port_out = if port.is_empty() || port.parse::<u16>().ok() == Some(default_port) { String::new() } else { format!(":{port}") };
    let (path_part, query, fragment) = {
        let (base, fragment) = tail.split_once('#').map_or((tail, None), |(p, f)| (p, Some(f)));
        let (path, query) = base.split_once('?').map_or((base, None), |(p, q)| (p, Some(q)));
        (path, query, fragment)
    };
    let path = segment_url_path(path_part);
    let userinfo = if host_start == 0 { String::new() } else {
        let raw = &authority[..host_start - 1];
        let encoded = raw.split_once(':').map_or_else(|| encode_text(raw, "user"), |(user, pass)| format!("{}:{}", encode_text(user, "user"), encode_text(pass, "user")));
        format!("{encoded}@")
    };
    let mut href = format!("{scheme}://{userinfo}{hostname}{port_out}{}", encode_text(&path, "path"));
    if let Some(query) = query { href.push('?'); href.push_str(&encode_text(query, "query")); }
    if let Some(fragment) = fragment { href.push('#'); href.push_str(&encode_text(fragment, "fragment")); }
    Some(href)
}

/// A valid HTTP(S) URL and its closing sentence punctuation left outside the destination.
pub fn linked_url(raw: &str) -> Option<LinkedUrl> {
    if raw.chars().any(is_js_whitespace) { return None; }
    let mut candidate = raw.trim_end_matches(|c| matches!(c, '.' | ',' | ';' | ':' | '!' | '?')).to_string();
    if candidate.is_empty() { return None; }
    let opens = candidate.chars().filter(|c| *c == '(').count();
    let closes = candidate.chars().filter(|c| *c == ')').count();
    if closes > opens { candidate = utf16_slice(&candidate, 0, utf16_len(&candidate) - (closes - opens)); }
    if candidate.ends_with(']') && !candidate.contains('[') { return None; }
    let href = parse_url(&candidate)?;
    let tail = utf16_slice(raw, utf16_len(&candidate), utf16_len(raw));
    Some(LinkedUrl { href, tail })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn builds_a_valid_external_anchor_without_touching_display_text() {
        assert_eq!(linked_url("https://huggingface.co/ISTA-DASLab/Inkling-2-Mini-GSQ-RCO-GGUF/tree/main"), Some(LinkedUrl { href: "https://huggingface.co/ISTA-DASLab/Inkling-2-Mini-GSQ-RCO-GGUF/tree/main".into(), tail: "".into() }));
        assert_eq!(linked_url("https://example.com/docs?q=ing").unwrap().href, "https://example.com/docs?q=ing");
        assert_eq!(linked_url("https://example.com).").unwrap(), LinkedUrl { href: "https://example.com/".into(), tail: ").".into() });
        assert_eq!(linked_url("https://example.com/foo(bar)).").unwrap(), LinkedUrl { href: "https://example.com/foo(bar)".into(), tail: ").".into() });
    }
    #[test]
    fn rejects_unknown_and_dangerous_links() {
        for raw in ["javascript:alert(1)", "file:///etc/passwd", "https://", "https://exa mple.com", "https://example.com]"] { assert!(linked_url(raw).is_none(), "{raw}"); }
    }
    #[test]
    fn normalizes_special_urls_and_unicode_hosts() {
        assert_eq!(linked_url("HTTP://EXAMPLE.COM:80/a/../b").unwrap().href, "http://example.com/b");
        assert_eq!(linked_url("https://λ.example/é").unwrap().href, "https://xn--wxa.example/%C3%A9");
    }
}
