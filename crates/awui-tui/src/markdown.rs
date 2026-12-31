//! CommonMark as measured terminal rows. The parser gives answers their real block
//! structure; `awui-view` supplies code colours, and this module only turns them
//! into the client's small set of theme roles. HTML stays inert text, and links
//! keep their destination visible in a terminal without hyperlink support.
use awui_view::highlight::{TokenKind, highlight_lines};
use crate::text::{Cell, bold, span, width as cell_width, wrap, wrap_indented};
use crate::theme::Role;
use pulldown_cmark::{Alignment, CodeBlockKind, Event, Options, Parser, Tag, TagEnd};

pub(crate) fn code_role(kind: TokenKind) -> Role {
    match kind { TokenKind::Comment => Role::CodeComment, TokenKind::String => Role::CodeString, TokenKind::Number | TokenKind::Literal => Role::CodeNumber, TokenKind::Keyword => Role::CodeKeyword, TokenKind::Type | TokenKind::Key | TokenKind::Heading => Role::CodeType, TokenKind::Plain => Role::CodePlain }
}

/// Render answers and opened thoughts with the same block rules. A quiet role
/// keeps reasoning subdued; code and headings retain their useful distinction.
pub fn rows(text: &str, width: usize, role: Role) -> Vec<Vec<Cell>> { linked_rows(text, width, role, false) }

pub fn linked_rows(text: &str, width: usize, role: Role, links: bool) -> Vec<Vec<Cell>> { Renderer::new(width, role, links).render(text) }

struct List { ordered: Option<u64>, marker_width: usize }
struct Code { language: Option<String>, label: Option<String>, source: String }
struct Table { aligns: Vec<Alignment>, rows: Vec<Vec<Vec<Cell>>>, current: Vec<Vec<Cell>> }
struct Link { destination: String, text: String }

struct Renderer {
    width: usize,
    role: Role,
    rows: Vec<Vec<Cell>>,
    line: Vec<Cell>,
    hang: Vec<Cell>,
    break_before_block: bool,
    paragraph_pending: bool,
    item_pending: bool,
    list_indents: Vec<usize>,
    lists: Vec<List>,
    bullet: Option<Cell>,
    quotes: usize,
    strong: usize,
    emphasis: usize,
    heading: bool,
    links: Vec<Link>,
    link_enabled: bool,
    code: Option<Code>,
    tables: Vec<Table>,
}

impl Renderer {
    fn new(width: usize, role: Role, link_enabled: bool) -> Self {
        Self { width, role, rows: Vec::new(), line: Vec::new(), hang: Vec::new(), break_before_block: false, paragraph_pending: false, item_pending: false, list_indents: Vec::new(), lists: Vec::new(), bullet: None, quotes: 0, strong: 0, emphasis: 0, heading: false, links: Vec::new(), link_enabled, code: None, tables: Vec::new() }
    }

    fn render(mut self, text: &str) -> Vec<Vec<Cell>> {
        let options = Options::ENABLE_TABLES | Options::ENABLE_STRIKETHROUGH | Options::ENABLE_TASKLISTS | Options::ENABLE_FOOTNOTES;
        for (event, _) in Parser::new_ext(text, options).into_offset_iter() {
            match event {
                Event::Start(tag) => self.start(tag),
                Event::End(tag) => self.end(tag),
                Event::Text(text) => {
                    if let Some(code) = self.code.as_mut() { code.source.push_str(&text); } else { self.text(&text); }
                }
                Event::Code(text) => self.code_span(&text),
                Event::InlineMath(text) | Event::DisplayMath(text) => self.code_span(&text),
                Event::Html(html) | Event::InlineHtml(html) => self.raw(&html),
                Event::FootnoteReference(name) => self.text(&format!("[^{name}]")),
                Event::SoftBreak => {
                    if let Some(code) = self.code.as_mut() { code.source.push('\n'); }
                    else if self.tables.is_empty() { self.finish_line(); }
                    else { self.text(" "); }
                }
                Event::Rule => {
                    self.finish_line();
                    self.paragraph_pending = false;
                    let rule = "─".repeat(self.width.saturating_sub(self.quotes.saturating_mul(2)));
                    self.plain_row(vec![span(&rule, Role::Muted)]);
                }
                Event::HardBreak => self.finish_line(),
                Event::TaskListMarker(done) => {
                    // Unlike a bullet, a task box gives the list's state at a glance.
                    let marker = if done { "[x] " } else { "[ ] " };
                    if let Some(bullet) = self.bullet.as_mut() { bullet.text.push_str(marker); } else { self.bullet = Some(span(marker, Role::Muted)); }
                }
            }
        }
        self.finish_line();
        self.rows
    }

    fn start(&mut self, tag: Tag<'_>) {
        match tag {
            Tag::Paragraph => {
                self.finish_line();
                // Inside a quote the blank keeps the quote's bar.
                if std::mem::take(&mut self.paragraph_pending) && self.lists.is_empty() { self.rows.push(vec![span("│ ", Role::Muted); self.quotes]); }
            }
            Tag::HtmlBlock => self.block(),
            Tag::Heading { .. } => {
                self.block();
                self.heading = true;
            }
            Tag::BlockQuote(_) => {
                self.block();
                self.quotes += 1;
            }
            Tag::CodeBlock(kind) => {
                self.block();
                let (label, language) = match kind {
                    CodeBlockKind::Indented => (None, None),
                    CodeBlockKind::Fenced(info) => {
                        let label = info.split_whitespace().next().unwrap_or("");
                        (Some(label.to_string()), language(label))
                    }
                };
                self.code = Some(Code { language, label, source: String::new() });
            }
            Tag::List(first) => {
                if let Some(indent) = self.list_indents.last_mut().filter(|indent| **indent == 0) { *indent = self.lists.last().map_or(2, |list| list.marker_width); }
                self.lists.push(List { ordered: first, marker_width: 0 });
                self.list_indents.push(0);
            }
            Tag::Item => {
                self.finish_line();
                self.list_indents.truncate(self.lists.len());
                if let Some(indent) = self.list_indents.last_mut() { *indent = 0; }
                if let Some(list) = self.lists.last_mut() { list.marker_width = 2; }
                let marker = match self.lists.last_mut() {
                    Some(List { ordered: Some(number), .. }) => { let marker = format!("{number}. "); *number = number.saturating_add(1); marker }
                    _ => "• ".into(),
                };
                if let Some(list) = self.lists.last_mut() { list.marker_width = cell_width(&marker); }
                self.bullet = Some(span(&marker, Role::Muted));
                self.item_pending = true;
            }
            Tag::FootnoteDefinition(name) => {
                self.block();
                self.bullet = Some(span(&format!("[^{name}] "), Role::Muted));
            }
            Tag::Table(aligns) => {
                self.block();
                self.tables.push(Table { aligns, rows: Vec::new(), current: Vec::new() });
            }
            Tag::TableHead | Tag::TableRow | Tag::TableCell | Tag::DefinitionList | Tag::DefinitionListTitle | Tag::DefinitionListDefinition => {}
            Tag::Strong => self.strong += 1,
            Tag::Emphasis | Tag::Superscript | Tag::Subscript => self.emphasis += 1,
            Tag::Strikethrough => {}
            Tag::Link { dest_url, .. } => self.links.push(Link { destination: dest_url.into_string(), text: String::new() }),
            Tag::Image { dest_url, .. } => self.text(&format!("(image: {dest_url})")),
            Tag::MetadataBlock(_) => {}
        }
    }

    fn end(&mut self, tag: TagEnd) {
        match tag {
            TagEnd::Paragraph | TagEnd::HtmlBlock => {
                self.finish_line();
                if self.lists.is_empty() && self.tables.is_empty() { self.spaced(); }
            }
            TagEnd::Heading(_) => {
                self.finish_line();
                self.heading = false;
                self.break_before_block = true;
            }
            TagEnd::BlockQuote(_) => {
                self.finish_line();
                self.quotes = self.quotes.saturating_sub(1);
                self.spaced();
            }
            TagEnd::CodeBlock => {
                if let Some(code) = self.code.take() { self.code_rows(code); }
                self.spaced();
            }
            TagEnd::List(_) => {
                self.finish_line();
                self.lists.pop();
                self.list_indents.pop();
                if self.lists.is_empty() { self.spaced(); }
            }
            TagEnd::Item => self.finish_line(),
            TagEnd::FootnoteDefinition => self.finish_line(),
            TagEnd::Table => {
                if let Some(table) = self.tables.pop() { self.table_rows(table); }
                self.spaced();
            }
            TagEnd::TableHead | TagEnd::TableRow => {
                if let Some(table) = self.tables.last_mut() {
                    let row = std::mem::take(&mut table.current);
                    if !row.is_empty() { table.rows.push(row); }
                }
            }
            TagEnd::TableCell => {
                let cell = std::mem::take(&mut self.line);
                self.hang.clear();
                self.bullet = None;
                if let Some(table) = self.tables.last_mut() { table.current.push(cell); }
            }
            TagEnd::Strong => self.strong = self.strong.saturating_sub(1),
            TagEnd::Emphasis | TagEnd::Superscript | TagEnd::Subscript => self.emphasis = self.emphasis.saturating_sub(1),
            TagEnd::Strikethrough => {}
            TagEnd::Link => {
                if let Some(link) = self.links.pop() {
                    if self.link_enabled {
                        let text = if link.text == link.destination || link.destination.strip_prefix("mailto:") == Some(link.text.as_str()) { format!("<{}>", link.destination) } else { link.text };
                        if self.line.is_empty() { self.prefix(); }
                        let mut cells = vec![span(&text, Role::Link)];
                        crate::links::mark_markdown(&mut cells, &link.destination);
                        self.line.extend(cells);
                    } else {
                        let text = if link.text == link.destination || link.destination.strip_prefix("mailto:") == Some(link.text.as_str()) { format!(" <{}>", link.destination) } else { format!(" ({})", link.destination) };
                        if self.line.is_empty() { self.prefix(); }
                        self.line.push(span(&text, Role::Muted));
                    }
                }
            }
            TagEnd::Image | TagEnd::MetadataBlock(_) | TagEnd::DefinitionList | TagEnd::DefinitionListTitle | TagEnd::DefinitionListDefinition => {}
        }
    }

    fn block(&mut self) {
        self.finish_line();
        if self.break_before_block && !self.rows.is_empty() { self.rows.push(Vec::new()); }
        self.break_before_block = false;
        self.paragraph_pending = false;
    }

    /// One blank before whatever block or paragraph comes next. A heading sets only `break_before_block`, so its own
    /// paragraph stays under it, and a list stays under the sentence that introduces it.
    fn spaced(&mut self) {
        self.break_before_block = true;
        self.paragraph_pending = true;
    }

    fn prefix(&mut self) {
        let mut prefix = Vec::new();
        for _ in 0..self.quotes { prefix.push(span("│ ", Role::Muted)); }
        for indent in self.list_indents.iter().filter(|indent| **indent > 0) { prefix.push(span(&" ".repeat(*indent), Role::Muted)); }
        // Rows after the first repeat the quote bar and stand under the item's text, not under its marker.
        self.hang = prefix.clone();
        if self.tables.is_empty() && self.list_indents.last().is_some_and(|indent| *indent == 0) {
            let marker = std::mem::take(&mut self.item_pending).then(|| self.bullet.take()).flatten();
            let under = marker.as_ref().map(|marker| cell_width(&marker.text)).or(self.lists.last().map(|list| list.marker_width)).unwrap_or(0);
            let space = span(&" ".repeat(under), Role::Muted);
            prefix.push(marker.unwrap_or_else(|| space.clone()));
            self.hang.push(space);
        }
        self.line.extend(prefix);
    }

    fn text(&mut self, text: &str) {
        for (at, part) in text.split('\n').enumerate() {
            if at > 0 { self.finish_line(); }
            if part.is_empty() { continue; }
            if self.line.is_empty() { self.prefix(); }
            let role = if !self.links.is_empty() { Role::Link } else { self.role };
            let cell = if self.heading || self.strong > 0 || self.emphasis > 0 { bold(part, role) } else { span(part, role) };
            if let Some(link) = self.links.last_mut() { link.text.push_str(part); }
            if self.link_enabled && self.links.is_empty() { self.line.extend(crate::links::mark_urls(vec![cell])); } else { self.line.push(cell); }
        }
    }

    fn code_span(&mut self, text: &str) {
        if self.line.is_empty() { self.prefix(); }
        self.line.push(span(text, Role::InlineCode));
    }

    fn raw(&mut self, html: &str) {
        // HTML is displayed, never admitted to the terminal as a control sequence.
        self.text(html);
    }

    fn finish_line(&mut self) {
        if self.line.is_empty() { return; }
        let line = std::mem::take(&mut self.line);
        let hang = std::mem::take(&mut self.hang);
        let indent: usize = hang.iter().map(|cell| cell_width(&cell.text)).sum();
        // `hang` has one cell for each cell `prefix` put on the line, and the same width.
        let mut prefix = line[..hang.len()].to_vec();
        for wrapped in wrap(&line[hang.len()..], self.width.saturating_sub(indent)) {
            prefix.extend(wrapped);
            self.rows.push(std::mem::replace(&mut prefix, hang.clone()));
        }
    }

    fn plain_row(&mut self, cells: Vec<Cell>) {
        let indent = self.quote_indent();
        let mut line = Vec::new();
        for _ in 0..self.quotes { line.push(span("│ ", Role::Muted)); }
        line.extend(cells);
        self.rows.extend(wrap_indented(&line, self.width, indent));
    }

    fn quote_indent(&self) -> usize { self.quotes.saturating_mul(2) }

    fn code_rows(&mut self, code: Code) {
        if let Some(label) = code.label.as_deref().filter(|label| !label.is_empty()) {
            self.rows.push(vec![crate::text::code(&format!("{} ", label), Role::CodeComment)]);
        }
        let marked = highlight_lines(&code.source, code.language.as_deref());
        let marked_count = marked.len();
        for (number, line) in marked.into_iter().enumerate() {
            if number + 1 == marked_count && line.first().is_some_and(|token| token.text.is_empty()) { continue; }
            let mut cells = Vec::new();
            for _ in 0..self.quotes { cells.push(span("│ ", Role::Muted)); }
            for _ in 0..=self.lists.len() { cells.push(crate::text::code("  ", Role::CodePlain)); }
            cells.extend(line.into_iter().map(|token| {
                crate::text::code(&token.text, code_role(token.kind))
            }));
            self.rows.extend(wrap(&cells, self.width));
        }
    }

    /// Columns set apart by space alone under a bold header. Numbers line up on the right, and a table
    /// too wide for its columns becomes one `Header  value` line per field.
    fn table_rows(&mut self, table: Table) {
        let columns = table.aligns.len().max(table.rows.iter().map(Vec::len).max().unwrap_or(0));
        if columns == 0 { return; }
        let words = |row: &[Vec<Cell>], column: usize| row.get(column).map(|cells| cells.iter().map(|cell| cell.text.as_str()).collect::<String>()).unwrap_or_default();
        let available = self.width.saturating_sub(self.quote_indent() + (columns - 1) * GAP);
        let quote = vec![span("│ ", Role::Muted); self.quotes];
        let widths = measured_columns(&table.rows, columns, available);
        let narrowed = widths.iter().enumerate().any(|(column, width)| *width < 4 && table.rows.iter().any(|row| cell_width(&words(row, column)) > *width));
        if available < columns || narrowed {
            let header = table.rows.first().cloned().unwrap_or_default();
            for (index, row) in table.rows.iter().enumerate().skip(1) {
                if index > 1 { self.rows.push(Vec::new()); }
                for column in 0..columns {
                    let mut cells = [quote.clone(), vec![bold(&words(&header, column), self.role), span("  ", Role::Muted)]].concat();
                    cells.extend(row.get(column).cloned().unwrap_or_default());
                    self.rows.extend(crate::text::wrap_indented(&cells, self.width.max(1), 2.min(self.width.saturating_sub(1))));
                }
            }
            return;
        }
        let numeric = |column: usize| table.rows.len() > 1 && table.rows.iter().skip(1).all(|row| { let text = words(row, column); let text = text.trim(); text.is_empty() || text.starts_with(|c: char| c.is_ascii_digit() || "+-−$€£~<>".contains(c)) && text.chars().any(|c| c.is_ascii_digit()) && text.chars().filter(|c| c.is_alphabetic()).count() <= 2 });
        let aligns = (0..columns).map(|column| match table.aligns.get(column) { Some(Alignment::None) | None if numeric(column) => Alignment::Right, Some(align) => *align, None => Alignment::None }).collect::<Vec<_>>();
        for (index, row) in table.rows.iter().enumerate() {
            let wrapped = (0..columns).map(|column| {
                let cells = row.get(column).cloned().unwrap_or_default();
                wrap(&if index == 0 { cells.into_iter().map(|cell| Cell { bold: true, ..cell }).collect::<Vec<_>>() } else { cells }, widths[column])
            }).collect::<Vec<_>>();
            for line in 0..wrapped.iter().map(Vec::len).max().unwrap_or(1) {
                let mut cells = quote.clone();
                for (column, &width) in widths.iter().enumerate() {
                    let content = wrapped[column].get(line).map_or(&[][..], Vec::as_slice);
                    let spare = width.saturating_sub(content.iter().map(|cell| cell_width(&cell.text)).sum());
                    let left = match aligns[column] { Alignment::Right => spare, Alignment::Center => spare / 2, _ => 0 };
                    let right = if column + 1 == columns { 0 } else { spare - left + GAP };
                    if left > 0 { cells.push(span(&" ".repeat(left), Role::Muted)); }
                    cells.extend_from_slice(content);
                    if right > 0 { cells.push(span(&" ".repeat(right), Role::Muted)); }
                }
                self.rows.push(cells);
            }
        }
    }
}

/// The space between two table columns.
const GAP: usize = 3;

/// Evenly narrow oversized columns, preserving a cell for every field.
fn measured_columns(rows: &[Vec<Vec<Cell>>], columns: usize, available: usize) -> Vec<usize> {
    let mut widths = (0..columns).map(|column| rows.iter().filter_map(|row| row.get(column)).map(|cells| cells.iter().map(|cell| cell_width(&cell.text)).sum::<usize>()).max().unwrap_or(1).max(1)).collect::<Vec<_>>();
    while widths.iter().sum::<usize>() > available {
        let Some((at, longest)) = widths.iter().copied().enumerate().max_by_key(|(index, width)| (*width, std::cmp::Reverse(*index))) else { break };
        if longest <= 1 { break; }
        widths[at] -= 1;
    }
    widths
}

/// The highlighter uses its file-language names; code fences do not need the
/// extra extensions that its file name mapper also knows.
fn language(name: &str) -> Option<String> {
    let name = match name.to_ascii_lowercase().as_str() {
        "ts" | "tsx" | "js" | "jsx" | "javascript" | "typescript" | "mjs" | "cjs" | "mts" | "cts" => "js",
        "rs" | "rust" => "rs", "py" | "python" => "py", "sh" | "bash" | "zsh" | "shell" => "sh",
        "yml" | "yaml" => "yaml", "md" | "markdown" => "md", "go" | "golang" => "go",
        "c" | "h" | "cpp" | "cc" | "cxx" | "hpp" | "java" | "zig" => "c",
        "json" | "nix" | "toml" | "css" | "html" | "sql" | "lua" | "rb" | "ruby" => name,
        _ => return None,
    };
    Some(name.into())
}

#[cfg(test)]
mod tests {
    use super::*;
    fn text(rows: &[Vec<Cell>]) -> String { rows.iter().map(|row| row.iter().map(|cell| cell.text.as_str()).collect::<String>()).collect::<Vec<_>>().join("\n") }

    #[test]
    fn ordered_items_keep_their_numbers_and_following_task_markers() {
        let text = text(&rows("3. Alpha [site](https://example.test)\n4. **Beta**\n   - [x] child\n", 90, Role::Text));
        assert_eq!(text, "3. Alpha site (https://example.test)\n4. Beta\n   • [x] child");
        let cells = rows("**strong**", 20, Role::Text);
        assert!(cells.iter().flatten().any(|cell| cell.text == "strong" && cell.bold));
    }

    #[test]
    fn answers_draw_blocks_tasks_links_and_highlighted_code() {
        let rows = rows("# Result\n\nUse **strong** and `inline()` with [docs](https://example.test).\n\n- [ ] Write\n- [x] Test\n  - nested item\n\n```rust\n// Explain\nlet answer: Answer = \"yes\";\n```\n", 80, Role::Text);
        let text = text(&rows);
        assert!(text.starts_with("Result\nUse"), "a heading needs no rule: {text}");
        assert!(text.contains("Use strong and inline() with docs (https://example.test)."), "{text}");
        assert!(text.contains("• [ ] Write\n• [x] Test\n  • nested item"), "{text}");
        assert!(text.contains("// Explain\n  let answer: Answer = \"yes\";"), "{text}");
        assert!(!text.contains("# Result"), "{text}");
        assert!(!text.contains("```"), "{text}");
        assert!(rows.iter().flatten().any(|cell| cell.text.contains("let") && cell.role == Role::CodeKeyword));
        assert!(rows.iter().flatten().any(|cell| cell.text.contains("strong") && cell.bold));
    }

    #[test]
    fn a_marked_line_inside_a_code_fence_stays_literal() {
        let text = text(&rows("```\n- [ ] not a task\n# not a heading\n```", 40, Role::Text));
        assert_eq!(text, "  - [ ] not a task\n  # not a heading");
    }

    #[test]
    fn tables_and_narrow_text_keep_their_shape() {
        let rendered = rows("Name | State\n:--- | ---:\nApp | Ready\n", 31, Role::Text);
        let rendered_text = text(&rendered);
        assert_eq!(rendered_text, "Name   State\nApp    Ready");
        assert_eq!(text(&rows("| File | Lines |\n|---|---|\n| a.rs | 9 |\n| b.rs | 1200 |\n", 40, Role::Text)), "File   Lines\na.rs       9\nb.rs    1200", "numbers line up");
        assert_eq!(text(&rows("| Name | Purpose | State |\n|---|---|---|\n| parser | reads | done |\n", 12, Role::Text)), "Name  parser\nPurpose\n  reads\nState  done");
        assert!(rendered.iter().all(|row| row.iter().map(|cell| cell_width(&cell.text)).sum::<usize>() <= 31));
        let rendered = rows("1. first item\n2. second item with **bold** and a [link](https://example.test)\n\n   continued paragraph\n", 60, Role::Text);
        assert!(text(&rendered).contains("1. first item\n2. second item with bold and a link (https://example.test)"));
        let rendered = rows("| A very long header | Short |\n| --- | ---: |\n| one two three four | x |\n", 18, Role::Text);
        assert!(rendered.iter().all(|row| row.iter().map(|cell| cell_width(&cell.text)).sum::<usize>() <= 18));
        for width in [0, 1, 2, 3, 4, 8, 15] {
            let text = text(&rows("# Heading\n\nA [link](https://example.test)\n\n- [x] long item\n", width, Role::Text));
            assert!(!text.contains('\0'));
        }
    }

    #[test]
    fn lists_hang_inline_code_and_fences_have_desktop_cells() {
        let rendered = rows("1. a long item which wraps onto another terminal line\n\nUse `x`.\n\n```rust\nlet x = 1;\n```\n", 24, Role::Text);
        let lines = text(&rendered);
        assert!(lines.contains("\n   "), "{lines}");
        assert!(lines.contains("rust "), "{lines}");
        assert!(lines.contains(" let x = 1;"), "{lines}");
        assert!(rendered.iter().flatten().any(|cell| cell.text == "x" && cell.role == Role::InlineCode));
        let theme = crate::shot::theme(false);
        let line = crate::view::line(&theme, &rendered.iter().flatten().cloned().collect::<Vec<_>>());
        assert!(line.spans.iter().any(|span| span.style.bg == theme.code_bg));
    }

    #[test]
    fn wrapped_rows_keep_every_word_and_stand_under_their_text() {
        let wrapped = text(&rows("A plain answer that runs past the edge.\n\n- `code` first and then more words\n\n> a quote that also wraps here", 20, Role::Text));
        assert_eq!(wrapped, "A plain answer that\nruns past the edge.\n• code first and\n  then more words\n\n│ a quote that also\n│ wraps here");
    }

    #[test]
    fn one_blank_sets_paragraphs_and_blocks_apart() {
        let text = text(&rows("## Title\nOne.\n\nTwo:\n\n- a\n- b\n\nThree.\n\n| H |\n|---|\n| x |\n\nFour.\n\n```\ncode\n```\nFive.\n\n> q\n>\n> r\n\nSix.\n\n- c\n\n## Next", 40, Role::Text));
        assert_eq!(text, "Title\nOne.\n\nTwo:\n• a\n• b\n\nThree.\n\nH\nx\n\nFour.\n\n  code\n\nFive.\n\n│ q\n│ \n│ r\n\nSix.\n• c\n\nNext");
    }

    #[test]
    fn quotes_and_soft_breaks_do_not_leave_markdown_delimiters_behind() {
        let text = text(&rows("> quoted line\n> continued\n\n***\n\nsite", 40, Role::Muted));
        assert_eq!(text, "│ quoted line\n│ continued\n────────────────────────────────────────\nsite");
    }
}
