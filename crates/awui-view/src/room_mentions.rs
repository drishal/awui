//! Room `@` mentions, ported from `src/web/room-mentions.ts`. A typed mention is found and
//! completed locally, while the response resolves to member ids rather than routing on text alone.
//! Handles are safe letters, digits, `_`, and `-`; rank controls completion and response order.

use serde::{Deserialize, Serialize};


/// Rune's byte caret as the JavaScript UTF-16 index the mention matcher uses.
pub fn caret_from_bytes(text: &str, caret: usize) -> usize { crate::strings::utf16_len(&text[..caret.min(text.len())]) }
const HANDLE_CHARS: usize = 32;
const MAX_MEMBERS: usize = 12;

/// The member data a room's mention matching reads.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct RoomMember {
    pub id: String,
    pub handle: String,
    pub enabled: bool,
    pub rank: f64,
    /// The rest of a room member is metadata: keep it when the server supplies it.
    #[serde(flatten)]
    pub extra: serde_json::Map<String, serde_json::Value>,
}

/// An unfinished mention under the caret, with indices in JavaScript UTF-16 code units.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MentionRange {
    /// Index of the `@` in the draft.
    pub start: usize,
    /// The caret, where the handle being typed ends.
    pub end: usize,
    /// What has been typed after the `@`, possibly empty.
    pub query: String,
}

fn whitespace(c: char) -> bool { c.is_whitespace() || c == '\u{feff}' }
fn handle_char(c: char) -> bool { c.is_ascii_alphanumeric() || matches!(c, '_' | '-') }
fn token(handle: &str) -> bool {
    let mut chars = handle.chars();
    chars.next().is_some_and(|first| first.is_ascii_alphanumeric()) && crate::strings::utf16_len(handle) <= HANDLE_CHARS && handle.chars().all(handle_char)
}

/// Find the mention being typed at `caret`. An `@` opens only at the start or after whitespace.
pub fn mention_range(text: &str, caret: usize) -> Option<MentionRange> {
    let mut at = None;
    for (index, character) in text.char_indices() {
        let position = crate::strings::utf16_len(&text[..index]);
        if position >= caret { break; }
        if character == '@' { at = Some(index); continue; }
        if whitespace(character) || !handle_char(character) { at = None; }
    }
    // A JavaScript for-loop examines code units, so an unmatched high surrogate in a valid native
    // string would be considered non-handle text. Walking Unicode scalars gives the same valid inputs.
    let at = at?;
    let start = crate::strings::utf16_len(&text[..at]);
    let query = crate::strings::utf16_slice(text, start + 1, caret);
    if crate::strings::utf16_len(&query) > HANDLE_CHARS { return None; }
    if at > 0 && text[..at].chars().next_back().is_some_and(|c| !whitespace(c)) { return None; }
    Some(MentionRange { start, end: caret, query })
}

/// Enabled members a prefix could mean, in rank order and then by member id.
pub fn match_members(members: &[RoomMember], query: &str) -> Vec<RoomMember> {
    let query = query.to_lowercase();
    let mut out: Vec<RoomMember> = members.iter().filter(|member| member.enabled && member.handle.to_lowercase().starts_with(&query)).cloned().collect();
    out.sort_by(|a, b| a.rank.total_cmp(&b.rank).then_with(|| a.id.cmp(&b.id)));
    out
}

/// A completed mention and the caret just after its trailing space.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InsertMention {
    pub text: String,
    pub caret: usize,
}

/// Replace the unfinished mention with `@handle `, without doubling an existing space.
pub fn insert_mention(text: &str, range: &MentionRange, handle: &str) -> InsertMention {
    let before = crate::strings::utf16_slice(text, 0, range.start);
    let after = crate::strings::utf16_slice(text, range.end, crate::strings::utf16_len(text));
    let insertion = format!("@{handle}{}", if after.chars().next().is_some_and(whitespace) { "" } else { " " });
    let caret = crate::strings::utf16_len(&before) + crate::strings::utf16_len(&insertion);
    InsertMention { text: before + &insertion + &after, caret }
}

/// One handle-shaped token and its bounds in JavaScript UTF-16 code units.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MentionToken {
    pub handle: String,
    pub start: usize,
    pub end: usize,
}

/// Every handle-shaped token at a start or after whitespace, from left to right.
pub fn mention_tokens(text: &str) -> Vec<MentionToken> {
    let mut tokens = Vec::new();
    let mut index = 0usize;
    for (offset, character) in text.char_indices() {
        if character != '@' { continue; }
        if index > 0 && text[..offset].chars().next_back().is_some_and(|c| !whitespace(c)) {
            index = offset + character.len_utf8();
            continue;
        }
        let after = &text[offset + 1..];
        let handle: String = after.chars().take_while(|c| handle_char(*c)).take(32).collect();
        if !token(&handle) {
            index = offset + character.len_utf8();
            continue;
        }
        let start = crate::strings::utf16_len(&text[..offset]);
        tokens.push(MentionToken { end: start + crate::strings::utf16_len(&handle) + 1, handle, start });
        index = offset + character.len_utf8();
    }
    tokens
}

/// Resolved member ids in rank order, and unknown or disabled handles as first encountered.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ResolvedMentions {
    pub ids: Vec<String>,
    pub unknown: Vec<String>,
}

/// Resolve handles case-insensitively, de-duplicate, and keep rank order. Unknown handles are
/// reported rather than silently dropped into a broadcast.
pub fn resolve_mentions(text: &str, members: &[RoomMember]) -> ResolvedMentions {
    let mut ids = Vec::new();
    let mut unknown = Vec::new();
    for token in mention_tokens(text) {
        let handle = token.handle.to_lowercase();
        // First enabled member wins a stale case-insensitive handle collision.
        let member = members.iter().find(|member| member.enabled && member.handle.to_lowercase() == handle);
        match member {
            Some(member) if ids.len() < MAX_MEMBERS && !ids.contains(&member.id) => ids.push(member.id.clone()),
            Some(_) => {}
            None => if !unknown.contains(&token.handle) { unknown.push(token.handle); },
        }
    }
    let mut ranked: Vec<RoomMember> = members.iter().filter(|member| ids.contains(&member.id)).cloned().collect();
    ranked.sort_by(|a, b| a.rank.total_cmp(&b.rank).then_with(|| a.id.cmp(&b.id)));
    ResolvedMentions { ids: ranked.into_iter().map(|member| member.id).collect(), unknown }
}

/// A safe lowercase handle from a display name, capped at 32 characters and never empty.
pub fn handle_from(name: &str) -> String {
    // Full NFKD tables are outside std. Preserve common Latin transliteration, then turn every
    // non-ASCII/non-handle character into a hyphen. Unmapped Unicode follows that separator rule.
    let mut slug = String::new();
    for character in name.chars().flat_map(decompose) {
        if character.is_ascii_alphanumeric() || character == '_' || character == '-' { slug.push(character.to_ascii_lowercase()); }
        else if slug.chars().next_back() != Some('-') { slug.push('-'); }
    }
    let trimmed = slug.trim_matches('-');
    let short: String = trimmed.chars().take(HANDLE_CHARS).collect();
    if short.is_empty() { "bot".into() } else { short }
}

/// The precomposed Latin and compatibility forms an ASCII handle can retain.
fn decompose(character: char) -> Vec<char> {
    let mapped = match character {
        // NFKD removes accent marks introduced by canonical decomposition.
        '\u{0300}'..='\u{036f}' => "",
        'À'..='Å' => "A", 'Ç' => "C", 'È'..='Ë' => "E", 'Ì'..='Ï' => "I", 'Ñ' => "N", 'Ò'..='Ö' | 'Ø' => "O", 'Ù'..='Ü' => "U", 'Ý' => "Y",
        'à'..='å' => "a", 'ç' => "c", 'è'..='ë' => "e", 'ì'..='ï' => "i", 'ñ' => "n", 'ò'..='ö' | 'ø' => "o", 'ù'..='ü' => "u", 'ý' | 'ÿ' => "y",
        'Ā'..='Ă' | 'Ą' => "A", 'ā'..='ă' | 'ą' => "a", 'Ć' | 'Ĉ' | 'Ċ' | 'Č' => "C", 'ć' | 'ĉ' | 'ċ' | 'č' => "c",
        'Ď' => "D", 'ď' => "d", 'Đ' => "D", 'đ' => "d", 'Ē' | 'Ĕ' | 'Ė' | 'Ę' | 'Ě' => "E", 'ē' | 'ĕ' | 'ė' | 'ę' | 'ě' => "e",
        'Ĝ' | 'Ğ' | 'Ġ' | 'Ģ' => "G", 'ĝ' | 'ğ' | 'ġ' | 'ģ' => "g", 'Ĥ' | 'Ħ' => "H", 'ĥ' | 'ħ' => "h",
        'Ĩ' | 'Ī' | 'Ĭ' | 'Į' | 'İ' => "I", 'ĩ' | 'ī' | 'ĭ' | 'į' | 'ı' => "i", 'Ĵ' => "J", 'ĵ' => "j", 'Ķ' => "K", 'ķ' => "k", 'Ĺ' | 'Ļ' | 'Ľ' | 'Ŀ' | 'Ł' => "L", 'ĺ' | 'ļ' | 'ľ' | 'ŀ' | 'ł' => "l",
        'Ń' | 'Ņ' | 'Ň' => "N", 'ń' | 'ņ' | 'ň' => "n", 'Ō' | 'Ŏ' | 'Ő' => "O", 'ō' | 'ŏ' | 'ő' => "o", 'Ŕ' | 'Ŗ' | 'Ř' => "R", 'ŕ' | 'ŗ' | 'ř' => "r",
        'Ś' | 'Ŝ' | 'Ş' | 'Š' => "S", 'ś' | 'ŝ' | 'ş' | 'š' => "s", 'Ţ' | 'Ť' | 'Ŧ' => "T", 'ţ' | 'ť' | 'ŧ' => "t",
        'Ũ' | 'Ū' | 'Ŭ' | 'Ů' | 'Ű' | 'Ų' => "U", 'ũ' | 'ū' | 'ŭ' | 'ů' | 'ű' | 'ų' => "u", 'Ŵ' => "W", 'ŵ' => "w", 'Ŷ' => "Y", 'ŷ' => "y", 'Ź' | 'Ż' | 'Ž' => "Z", 'ź' | 'ż' | 'ž' => "z",
        'ß' => "ss", 'Æ' => "AE", 'æ' => "ae", 'Œ' => "OE", 'œ' => "oe", 'Þ' => "TH", 'þ' => "th", 'Ð' => "D", 'ð' => "d", 'ŉ' => "'n",
        'Ⅰ' => "I", 'Ⅱ' => "II", 'Ⅲ' => "III", 'Ⅳ' => "IV", 'Ⅴ' => "V", 'Ⅵ' => "VI", 'Ⅶ' => "VII", 'Ⅷ' => "VIII", 'Ⅸ' => "IX", 'Ⅹ' => "X",
        'ⅰ' => "i", 'ⅱ' => "ii", 'ⅲ' => "iii", 'ⅳ' => "iv", 'ⅴ' => "v", 'ⅵ' => "vi", 'ⅶ' => "vii", 'ⅷ' => "viii", 'ⅸ' => "ix", 'ⅹ' => "x",
        '①' => "1", '②' => "2", '③' => "3", '④' => "4", '⑤' => "5", '⑥' => "6", '⑦' => "7", '⑧' => "8", '⑨' => "9", '⑩' => "10",
        other => return vec![other],
    };
    mapped.chars().collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn member(id: &str, handle: &str, rank: f64, enabled: bool) -> RoomMember { RoomMember { id: id.into(), handle: handle.into(), enabled, rank, extra: Default::default() } }
    fn roster() -> Vec<RoomMember> {
        vec![member("m1", "atlas", 0.0, true), member("m2", "scout", 1.0, true), member("m3", "skeptic", 2.0, true), member("m4", "off", 3.0, false)]
    }

    #[test]
    fn finds_only_mentions_at_a_draft_boundary() {
        assert_eq!(mention_range("@sc", 3), Some(MentionRange { start: 0, end: 3, query: "sc".into() }));
        assert_eq!(mention_range("compare @ske", 12), Some(MentionRange { start: 8, end: 12, query: "ske".into() }));
        assert_eq!(mention_range("compare @ske", 9), Some(MentionRange { start: 8, end: 9, query: String::new() }));
        for invalid in ["me@example.com", "a@b", "done@", "(@scout)", "@scout more"] { assert_eq!(mention_range(invalid, invalid.len()), None); }
        assert_eq!(mention_range(&format!("@{}", "a".repeat(40)), 41), None);
        assert_eq!(mention_range("hi @", 4), Some(MentionRange { start: 3, end: 4, query: String::new() }));
    }

    #[test]
    fn ranks_enabled_prefix_matches_and_inserts_without_double_space() {
        let members = roster();
        assert_eq!(match_members(&members, "s").iter().map(|member| member.handle.as_str()).collect::<Vec<_>>(), ["scout", "skeptic"]);
        assert_eq!(match_members(&members, "SC").len(), 1);
        assert_eq!(match_members(&members, "").len(), 3);
        let tied = [member("z", "zulu", 1.0, true), member("a", "alpha", 1.0, true)];
        assert_eq!(match_members(&tied, "").iter().map(|member| member.id.as_str()).collect::<Vec<_>>(), ["a", "z"]);
        let range = mention_range("ask @sc and wait", 7).unwrap();
        assert_eq!(insert_mention("ask @sc and wait", &range, "scout"), InsertMention { text: "ask @scout and wait".into(), caret: 10 });
        assert_eq!(insert_mention("@sc", &mention_range("@sc", 3).unwrap(), "scout").text, "@scout ");
    }

    #[test]
    fn tokens_are_anchored_and_bounded() {
        let text = "@atlas and @skeptic, not me@home.com";
        assert_eq!(mention_tokens(text).iter().map(|token| token.handle.as_str()).collect::<Vec<_>>(), ["atlas", "skeptic"]);
        assert_eq!(mention_tokens("x @a"), vec![MentionToken { handle: "a".into(), start: 2, end: 4 }]);
        assert!(mention_tokens("x @1 also@two @a_b-c").iter().any(|token| token.handle == "a_b-c"));
        assert_eq!(mention_tokens(&format!("@{}", "a".repeat(33)))[0].handle, "a".repeat(32));
    }

    #[test]
    fn resolves_ids_in_room_order_and_reports_unknown_handles_once() {
        let resolved = resolve_mentions("@skeptic @atlas @ghost @off @Atlas", &roster());
        assert_eq!(resolved.ids, ["m1", "m3"]);
        assert_eq!(resolved.unknown, ["ghost", "off"]);
        assert_eq!(resolve_mentions("hello room", &roster()).ids, Vec::<String>::new());
        let duplicates = (0..24).map(|_| "@Atlas").collect::<Vec<_>>().join(" ");
        assert_eq!(resolve_mentions(&duplicates, &roster()).ids, ["m1"]);
    }

    #[test]
    fn makes_safe_bounded_handles() {
        assert_eq!(handle_from("Atlas Prime"), "atlas-prime");
        assert_eq!(handle_from("  Scout!! "), "scout");
        assert_eq!(handle_from("!!!"), "bot");
        assert_eq!(handle_from(&"a".repeat(60)).len(), 32);
        assert_eq!(handle_from("!!alphabet!!"), "alphabet");
        assert_eq!(handle_from(""), "bot");
    }
}
