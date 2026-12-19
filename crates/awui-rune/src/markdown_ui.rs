//! The assistant Markdown builder's web policy (`src/web/components/Markdown.tsx`): raw HTML draws
//! as its literal text, a lone tilde never strikes, and only http(s)/mailto destinations are links,
//! opened through Rune's open-url route.
//!
//! The same dialect and input transform feed `find_ui`'s Markdown search, so a highlight maps back
//! to the raw source bytes regardless of the escaped tildes.

use std::ops::Range;

use rune_kit::markdown::{Case, Dialect, InputEdit, InputTransform};

/// The parse dialect: raw HTML is text, as the web's Markdown shows it (no rehype-raw).
pub fn dialect() -> Dialect {
    Dialect::new().html_as_text(true)
}

/// The pre-parse transform: escape every lone tilde outside code, destinations, HTML and URLs.
pub fn transform() -> InputTransform {
    InputTransform::new(|slice| {
        awui_view::markdown::single_tilde_escapes(slice)
            .into_iter()
            .map(|range| InputEdit::new(range, "\\~"))
            .collect()
    })
}

/// Configure an assistant Markdown view with the web's safe links, single-tilde prose, and
/// alt-text-only remote images (no broken-image glyph, no zoom cursor, never fetching URLs).
pub fn configure(markdown: rune_kit::Markdown) -> rune_kit::Markdown {
    markdown
        .dialect(dialect())
        .input_transform(transform())
        .missing_image(rune_kit::markdown::MissingImage::AltText)
        .link_targets(|url| awui_view::markdown::safe_url(url))
        .on_link_tx(|s: &mut crate::State, url: &str, tx: &mut rune::Tx| {
            if let Err(error) = tx.open_url(url) {
                let now = s.now;
                s.toasts.push("open-link-failed", &format!("Could not open the link: {error}"), crate::toasts::Kind::Danger, now);
            }
        })
}

/// Find the query's source byte ranges in a Markdown block parsed the same way `configure` draws it.
pub fn find(source: &str, query: &str) -> Vec<Vec<Range<usize>>> {
    rune_kit::markdown::find_with_transform(source, query, Case::Insensitive, dialect(), &transform())
}
