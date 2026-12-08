//! `src/shared/breakdown.ts` against `awui_view::breakdown`.
mod common;
use awui_view::breakdown;
use common::{arg, check, str};
use serde_json::json;

#[test]
fn breakdown_answers_as_the_web_does() {
    check("breakdown", |fun, args| {
        let rules = || args.get(1).map(|v| arg::<breakdown::BreakdownRules>(std::slice::from_ref(v), 0));
        Some(match fun {
            "matchesGlob" => json!(breakdown::matches_glob(str(args, 0), str(args, 1))),
            "bucketOf" => json!(breakdown::bucket_of(str(args, 0), rules().as_ref())),
            "breakdown" => json!(breakdown::breakdown(&arg::<Vec<breakdown::BreakdownFile>>(args, 0), rules().as_ref())),
            "breakdownText" => json!(breakdown::breakdown_text(&arg::<Vec<breakdown::BucketCount>>(args, 0))),
            "breakdownTitle" => json!(breakdown::breakdown_title(&arg::<Vec<breakdown::BucketCount>>(args, 0), rules().as_ref())),
            "bucketName" => json!(breakdown::bucket_name(arg(args, 0))),
            "defaultRules" => json!(breakdown::default_breakdown_rules()),
            "bucketNames" => json!(breakdown::CODE_BUCKETS.map(breakdown::bucket_name)),
            _ => return None,
        })
    });
}
