//! The shared memory book's data model (`src/web/memory.ts`): chapter groups, the scope
//! filter, search hits by chapter and section, and count wording. No drawing here; the
//! native client draws these rows and sends the matching queries.
use awui_client::{MemoryAppendixRow, MemoryChapterRow, MemoryChangeView, MemoryList};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MemoryViewScope {
    All,
    User,
    Project,
    Appendices,
}

impl MemoryViewScope {
    pub fn as_str(self) -> &'static str {
        match self { Self::All => "all", Self::User => "user", Self::Project => "project", Self::Appendices => "appendices" }
    }
}

/// What `GET /api/memory` takes, left out where the scope or query does not name one.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MemoryQuery {
    pub scope: Option<&'static str>,
    pub project: Option<String>,
    pub query: Option<String>,
}

pub fn memory_query(scope: MemoryViewScope, project: Option<&str>, query: &str) -> MemoryQuery {
    let trimmed = query.trim();
    MemoryQuery {
        scope: match scope { MemoryViewScope::User => Some("user"), MemoryViewScope::Project => Some("project"), _ => None },
        project: if scope == MemoryViewScope::Project { project.filter(|id| !id.is_empty()).map(String::from) } else { None },
        query: (trimmed.chars().count() >= 2).then(|| trimmed.to_string()),
    }
}

pub fn filter_memory(list: MemoryList, scope: MemoryViewScope) -> MemoryList {
    match scope {
        MemoryViewScope::User => MemoryList { chapters: list.chapters.into_iter().filter(|c| c.scope == "user").collect(), appendices: Vec::new(), hits: list.hits },
        // The book returns You appendices in every listing; only You hides those too.
        MemoryViewScope::Appendices => MemoryList { chapters: Vec::new(), appendices: list.appendices, hits: list.hits },
        _ => list,
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct MemoryChapterGroup {
    pub rel: String,
    pub title: String,
    pub summary: String,
    pub notes: u32,
    pub appendix: bool,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct MemoryProjectGroup {
    pub id: String,
    pub title: String,
    pub chapters: Vec<MemoryChapterGroup>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct MemoryGroups {
    pub you: Vec<MemoryChapterGroup>,
    pub projects: Vec<MemoryProjectGroup>,
}

fn chapter_group(c: &MemoryChapterRow) -> MemoryChapterGroup {
    MemoryChapterGroup { rel: c.rel.clone(), title: c.title.clone(), summary: c.summary.clone(), notes: c.notes, appendix: false }
}

fn appendix_group(a: &MemoryAppendixRow) -> MemoryChapterGroup {
    MemoryChapterGroup { rel: a.rel.clone(), title: a.summary.clone(), summary: a.date.clone(), notes: 0, appendix: true }
}

/// You means `user/` on disk; project ids stay intact so a query uses the same one.
pub fn memory_groups(list: &MemoryList) -> MemoryGroups {
    let mut you = Vec::new();
    let mut projects: Vec<MemoryProjectGroup> = Vec::new();
    let mut add = |row: MemoryChapterGroup, scope: &str, project: Option<&str>| {
        if scope == "user" { you.push(row); return; }
        let id = project.filter(|id| !id.is_empty()).unwrap_or("machine");
        if let Some(group) = projects.iter_mut().find(|group| group.id == id) {
            group.chapters.push(row);
        } else {
            projects.push(MemoryProjectGroup { id: id.to_string(), title: id.to_string(), chapters: vec![row] });
        }
    };
    for c in &list.chapters { add(chapter_group(c), &c.scope, c.project.as_deref()); }
    for a in &list.appendices { add(appendix_group(a), &a.scope, a.project.as_deref()); }
    MemoryGroups { you, projects }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct MemoryHitSection {
    pub rel: String,
    pub section: String,
    pub text: String,
    pub score: f64,
    pub title: String,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct MemoryHitGroup {
    pub rel: String,
    pub title: String,
    pub sections: Vec<MemoryHitSection>,
}

pub fn memory_hit_groups(list: &MemoryList) -> Vec<MemoryHitGroup> {
    let mut groups: Vec<MemoryHitGroup> = Vec::new();
    for hit in list.hits.as_deref().unwrap_or(&[]) {
        if !groups.iter().any(|group| group.rel == hit.rel) {
            let title = list.chapters.iter().find(|c| c.rel == hit.rel).map(|c| c.title.clone())
                .or_else(|| list.appendices.iter().find(|a| a.rel == hit.rel).map(|a| a.summary.clone()))
                .unwrap_or_else(|| hit.rel.clone());
            groups.push(MemoryHitGroup { rel: hit.rel.clone(), title: title.clone(), sections: Vec::new() });
        }
        let title = groups.iter().find(|group| group.rel == hit.rel).map(|group| group.title.clone()).unwrap_or_default();
        groups.iter_mut().find(|group| group.rel == hit.rel).unwrap().sections.push(MemoryHitSection {
            rel: hit.rel.clone(),
            section: hit.section.clone(),
            text: hit.text.clone(),
            score: hit.score,
            title,
        });
    }
    groups
}

pub fn count_words(count: usize, noun: &str) -> String {
    let plural = if count == 1 { noun.to_string() } else if noun == "appendix" { "appendices".to_string() } else { format!("{noun}s") };
    format!("{count} {plural}")
}

pub fn memory_change_words(change: &MemoryChangeView) -> String {
    // The server records every applyNote as "edit"; its sentence distinguishes add, edit and delete.
    let kind = if change.kind == "appendix-save" { "Appendix saved" }
        else if change.kind == "appendix-delete" { "Appendix deleted" }
        else if starts_word(&change.note, "Added") { "Note added" }
        else if starts_word(&change.note, "Deleted") { "Note deleted" }
        else { "Note edited" };
    let note: String = change.note.chars().take(90).collect();
    let shown = if note.chars().count() > 90 { format!("{}…", note.chars().take(89).collect::<String>()) } else { change.note.clone() };
    format!("{kind}: {shown}")
}

/// The web's `/^word\b/i`: a case-insensitive prefix that ends at a word boundary, as `Added:` does.
fn starts_word(text: &str, word: &str) -> bool {
    text.len() >= word.len() && text[..word.len()].eq_ignore_ascii_case(word)
        && !text[word.len()..].chars().next().is_some_and(|c| c.is_alphanumeric() || c == '_')
}


/// One bullet as the server edits it: its full line, without the bullet marker.
pub fn bullets_of(text: &str) -> Vec<String> {
    text.split('\n').filter(|line| line.starts_with("- ")).map(|line| line[2..].to_string()).collect()
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct MemoryViewerRow {
    pub key: String,
    pub label: String,
    pub note: Option<String>,
    pub edit: bool,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct MemorySectionView {
    pub heading: String,
    pub text: String,
    pub rows: Vec<MemoryViewerRow>,
}

/// A note bullet's label: the full line without its leading `YYYY-MM-DD · ` date.
fn note_label(note: &str) -> String {
    let bytes = note.as_bytes();
    if bytes.len() >= 13 && bytes[..4].iter().all(u8::is_ascii_digit) && bytes[4] == b'-' && bytes[5..7].iter().all(u8::is_ascii_digit)
        && bytes[7] == b'-' && bytes[8..10].iter().all(u8::is_ascii_digit) && note[10..].starts_with(" · ")
    {
        return note[13..].to_string();
    }
    note.to_string()
}

/// Split only the h2 headings the book schema defines; other Markdown stays whole.
pub fn memory_sections(text: &str) -> Vec<MemorySectionView> {
    let mut starts: Vec<(usize, String)> = Vec::new();
    let mut offset = 0usize;
    for line in text.split_inclusive('\n') {
        let body = line.strip_suffix('\n').unwrap_or(line).strip_suffix('\r').unwrap_or(line.strip_suffix('\n').unwrap_or(line));
        if let Some(heading) = body.strip_prefix("## ") {
            if !heading.is_empty() {
                starts.push((offset, heading.trim().to_string()));
            }
        }
        offset += line.len();
    }
    // Frontmatter is the book's metadata, not a section's prose.
    if starts.is_empty() {
        return vec![MemorySectionView { heading: "Document".into(), text: strip_frontmatter(text).to_string(), rows: Vec::new() }];
    }
    starts.iter().enumerate().map(|(i, (at, heading))| {
        let end = starts.get(i + 1).map(|next| next.0).unwrap_or(text.len());
        let section_text = text[*at..end].trim().to_string();
        let rows = bullets_of(&section_text).into_iter().map(|note| {
            let label = note_label(&note);
            MemoryViewerRow { key: note.clone(), label, note: Some(note), edit: true }
        }).collect();
        MemorySectionView { heading: heading.clone(), text: section_text, rows }
    }).collect()
}

/// Remove a leading `---\n…\n---\n?` frontmatter block, as the web's `memorySections` does.
fn strip_frontmatter(text: &str) -> &str {
    let Some(rest) = text.strip_prefix("---\n") else { return text };
    let Some(end) = rest.find("\n---\n") else {
        return if rest.ends_with("\n---") { "" } else { text };
    };
    &rest[end + 5..]
}

pub fn memory_document_rows(text: &str) -> Vec<MemorySectionView> {
    memory_sections(text)
}

#[cfg(test)]
mod tests {
    use super::*;
    use awui_client::MemoryHitRow;

    fn list() -> MemoryList {
        MemoryList {
            chapters: vec![
                MemoryChapterRow { rel: "user/preferences.md".into(), scope: "user".into(), chapter: "preferences".into(), title: "Preferences".into(), summary: "How you work".into(), sections: vec!["Style".into()], notes: 2, ..Default::default() },
                MemoryChapterRow { rel: "projects/github-com-drishal-awui/decisions.md".into(), scope: "project".into(), project: Some("github-com-drishal-awui".into()), chapter: "decisions".into(), title: "Decisions".into(), summary: "Choices".into(), sections: vec!["UI".into()], notes: 1, ..Default::default() },
            ],
            appendices: vec![
                MemoryAppendixRow { rel: "user/appendix/port-evidence.md".into(), scope: "user".into(), summary: "Port evidence".into(), date: "2026-12-24".into(), ..Default::default() },
                MemoryAppendixRow { rel: "projects/github-com-drishal-awui/appendix/ui.md".into(), scope: "project".into(), project: Some("github-com-drishal-awui".into()), summary: "UI check".into(), date: "2026-12-25".into(), ..Default::default() },
            ],
            hits: Some(vec![
                MemoryHitRow { rel: "user/preferences.md".into(), section: "Style".into(), text: "## Style\n- concise".into(), score: 4.0 },
                MemoryHitRow { rel: "user/preferences.md".into(), section: "Style".into(), text: "- concise".into(), score: 3.0 },
                MemoryHitRow { rel: "user/appendix/port-evidence.md".into(), section: String::new(), text: "# Port evidence".into(), score: 2.0 },
            ]),
        }
    }

    #[test]
    fn groups_you_and_project_chapters_with_appendices_under_the_same_ids() {
        let groups = memory_groups(&list());
        assert_eq!(groups.you.iter().map(|c| c.rel.as_str()).collect::<Vec<_>>(), ["user/preferences.md", "user/appendix/port-evidence.md"]);
        assert_eq!(groups.projects.len(), 1);
        assert_eq!(groups.projects[0].id, "github-com-drishal-awui");
        assert_eq!(groups.projects[0].chapters.iter().map(|c| c.appendix).collect::<Vec<_>>(), [false, true]);
    }

    #[test]
    fn makes_appendices_a_real_local_filter_and_scopes_project_searches() {
        assert!(filter_memory(list(), MemoryViewScope::Appendices).chapters.is_empty());
        assert_eq!(filter_memory(list(), MemoryViewScope::Appendices).appendices.len(), 2);
        assert!(filter_memory(list(), MemoryViewScope::User).appendices.is_empty());
        assert_eq!(filter_memory(list(), MemoryViewScope::Project).appendices.iter().map(|a| a.scope.as_str()).collect::<Vec<_>>(), ["user", "project"]);
        assert_eq!(filter_memory(list(), MemoryViewScope::User).chapters.iter().map(|c| c.scope.as_str()).collect::<Vec<_>>(), ["user"]);
        assert_eq!(filter_memory(list(), MemoryViewScope::All), list());
        assert_eq!(memory_query(MemoryViewScope::Project, Some("github-com-drishal-awui"), "  compact  "), MemoryQuery { scope: Some("project"), project: Some("github-com-drishal-awui".into()), query: Some("compact".into()) });
        assert_eq!(memory_query(MemoryViewScope::All, None, "x"), MemoryQuery::default());
    }

    #[test]
    fn groups_hits_by_chapter_and_section_without_inventing_a_heading() {
        let groups = memory_hit_groups(&list());
        assert_eq!(groups.len(), 2);
        assert_eq!(groups[0].title, "Preferences");
        assert_eq!(groups[0].sections.iter().map(|h| h.section.as_str()).collect::<Vec<_>>(), ["Style", "Style"]);
        assert_eq!(groups[1].title, "Port evidence");
        assert_eq!(groups[1].sections[0].section, "");
    }

    #[test]
    fn splits_book_h2_sections_and_gives_edit_controls_the_exact_full_note_line() {
        let sections = memory_sections("# Preferences\n\n## Style\n- 2026-12-24 · concise\n- no filler\n\n## Environment\n- NixOS\n");
        assert_eq!(sections.iter().map(|s| s.heading.as_str()).collect::<Vec<_>>(), ["Style", "Environment"]);
        let row = &sections[0].rows[1];
        assert_eq!(row.label, "no filler");
        assert_eq!(row.note.as_deref(), Some("no filler"));
        assert!(row.edit);
        assert_eq!(memory_document_rows("# Evidence\nplain markdown"), vec![MemorySectionView { heading: "Document".into(), text: "# Evidence\nplain markdown".into(), rows: Vec::new() }]);
        assert_eq!(memory_document_rows("---\nsummary: Evidence\n---\n# Evidence\nplain markdown")[0].text, "# Evidence\nplain markdown");
        assert_eq!(bullets_of("- date · note\nnot a bullet"), vec!["date · note"]);
    }

    #[test]
    fn words_counts_and_change_rows() {
        assert_eq!(count_words(1, "chapter"), "1 chapter");
        assert_eq!(count_words(2, "appendix"), "2 appendices");
        let change = |note: &str| MemoryChangeView { id: "c".into(), at: 1.0, kind: "edit".into(), rel: "user/preferences.md".into(), note: note.into(), undone: false };
        assert_eq!(memory_change_words(&change("Added: concise")), "Note added: Added: concise");
        assert_eq!(memory_change_words(&change("Deleted: concise")), "Note deleted: Deleted: concise");
    }
}
