//! `src/web/waterfall.ts` against `awui_view::waterfall`. Tool wording and chip selection are computed by the
//! golden fixture with their existing TS helpers, then passed as explicit inputs alongside the clock.
mod common;
use awui_view::{turns::Turn, waterfall};
use common::{arg, check, num};
use serde_json::json;

#[test]
fn waterfall_answers_as_the_web_does() {
    check("waterfall", |fun, args| {
        Some(match fun {
            "niceStep" => json!(waterfall::nice_step(num(args, 0), if args.len() > 1 { num(args, 1) } else { 5.0 })),
            "niceAxis" => json!(waterfall::nice_axis(num(args, 0))),
            "tickLabel" => json!(waterfall::tick_label(num(args, 0), num(args, 1))),
            "atLabel" => json!(waterfall::at_label(num(args, 0))),
            "rowName" => json!(waterfall::row_name(&arg(args, 0))),
            "turnWaterfall" => json!(waterfall::turn_waterfall(&arg::<Turn>(args, 0), &args[1], num(args, 2))),
            _ => return None,
        })
    });
}
