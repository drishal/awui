//! `src/web/forecast.ts` against `awui_view::forecast`.
mod common;
use common::{arg, check, num, str};
use serde_json::json;

#[test]
fn forecast_answers_as_the_web_does() {
    use awui_view::{forecast, usage};
    check("forecast", |fun, args| {
        Some(match fun {
            "runway" => {
                let by_day: Vec<usage::UsageDay> = args[0].as_array().unwrap().iter().map(|d| arg(&[d.clone()], 0)).collect();
                let opts: forecast::RunwayOptions = arg(args, 1);
                json!(forecast::runway(&by_day, &opts))
            }
            "limitWindowMs" => json!(forecast::limit_window_ms(str(args, 0))),
            "limitPace" => json!(forecast::limit_pace(&arg(args, 0), num(args, 1))),
            "limitsDetail" => {
                let limits: usage::UsageLimitsInput = arg(args, 0);
                json!(forecast::limits_detail(&limits, num(args, 1)))
            }
            _ => return None,
        })
    });
}
