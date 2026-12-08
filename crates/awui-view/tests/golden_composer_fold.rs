//! `src/web/composer-fold.ts` against `awui_view::composer_fold`.
mod common;
use awui_view::composer_fold::{composer_folded, FoldState};
use common::{arg, check};
use serde_json::json;

#[test]
fn composer_fold_answers_as_the_web_does() {
    check("composer-fold", |fun, args| match fun {
        "composerFolded" => Some(json!(composer_folded(&arg::<FoldState>(args, 0)))),
        _ => None,
    });
}
