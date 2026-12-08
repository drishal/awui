//! What the file viewer can show besides a file's source: Markdown rendered as the page it describes,
//! or the file's HTML or raster image. Extension decides the offer; server bytes stay behind its own policy.

use serde::{Deserialize, Serialize};

/// A rendered file preview family.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PreviewKind { Markdown, Html, Image }

/// The rendered view the viewer offers for `path`, or null for plain source.
pub fn preview_kind(path: &str) -> Option<PreviewKind> {
    let dot = path.rfind('.')?;
    // A dotfile (".md") has no extension, and a name ending in a dot has none either.
    if dot == 0 || dot == path.len() - 1 { return None; }
    let extension = path[dot + 1..].to_ascii_lowercase();
    if matches!(extension.as_str(), "md" | "markdown") { Some(PreviewKind::Markdown) }
    else if matches!(extension.as_str(), "html" | "htm") { Some(PreviewKind::Html) }
    // SVG is source: it can run script. The media route accepts only these raster shapes.
    else if matches!(extension.as_str(), "png" | "jpg" | "jpeg" | "gif" | "webp") { Some(PreviewKind::Image) }
    else { None }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn markdown_html_and_raster_files_get_a_preview() {
        assert_eq!(preview_kind("README.md"), Some(PreviewKind::Markdown));
        assert_eq!(preview_kind("src/markdown.markdown"), Some(PreviewKind::Markdown));
        assert_eq!(preview_kind("page.HTML"), Some(PreviewKind::Html));
        assert_eq!(preview_kind("page.htm"), Some(PreviewKind::Html));
        for path in ["a.png", "a.JPG", "a.jpeg", "a.gif", "a.webp"] { assert_eq!(preview_kind(path), Some(PreviewKind::Image)); }
    }

    #[test]
    fn source_dotfiles_and_missing_extensions_stay_plain() {
        for path in ["a.txt", ".md", "name.", "no-extension", "a.svg", "a.png.exe", "", "/md"] { assert_eq!(preview_kind(path), None); }
    }
}
