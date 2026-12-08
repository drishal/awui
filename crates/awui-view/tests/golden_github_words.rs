//! `src/shared/github-words.ts` against `awui_view::github_words`.
mod common;
use awui_client::{GithubCheck, PrStack, PrStackLayer, PrStackRefusal};
use awui_view::github_words;
use common::{arg, check, num, str};
use serde_json::json;

#[test]
fn github_words_answer_as_the_web_does() {
    check("github-words", |fun, args| {
        Some(match fun {
            "checkFailed" => json!(github_words::check_failed(str(args, 0))),
            "checkTally" => json!(github_words::check_tally(&arg::<Vec<GithubCheck>>(args, 0))),
            "checkWords" => json!(github_words::check_words(&arg::<Vec<GithubCheck>>(args, 0))),
            "prNumberOf" => json!(github_words::pr_number_of(str(args, 0))),
            "upstreamWords" => json!(github_words::upstream_words(args[0]["upstream"].as_str(), num(&[args[0]["ahead"].clone()], 0))),
            "layerWord" => json!(github_words::layer_word(str(args, 0))),
            "layerChecks" => json!(github_words::layer_checks(&arg::<PrStackLayer>(args, 0))),
            "mergeable" => json!(github_words::mergeable(&arg::<PrStack>(args, 0))),
            "mergeNotes" => {
                let refusal = args[0].get("refusal").cloned().filter(|value| !value.is_null()).map(serde_json::from_value::<PrStackRefusal>).transpose().unwrap();
                let archives = arg::<Vec<PrStackRefusal>>(&[args[0]["archiveRefusals"].clone()], 0);
                json!(github_words::merge_notes(refusal.as_ref(), &archives))
            }
            _ => return None,
        })
    });
}
