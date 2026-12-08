//! `src/web/agent-order.ts` against `awui_view::agent_order`.
mod common;
use awui_view::agent_order::{self, AgentRow, HarnessLineInput};
use common::{arg, check, num, str};
use serde_json::json;

#[test]
fn agent_order_answers_as_the_web_does() {
    check("agent-order", |fun, args| {
        Some(match fun {
            "arrangeHarnesses" => json!(agent_order::arrange_harnesses(&arg::<Vec<AgentRow>>(args, 0), &arg::<Vec<String>>(args, 1), |row| row.id.as_str())),
            "moveId" => json!(agent_order::move_id(&arg::<Vec<String>>(args, 0), num(args, 1), num(args, 2)).unwrap_or_else(|| arg::<Vec<String>>(args, 0))),
            "startHarnessOf" => json!(agent_order::start_harness_of(&arg::<Vec<AgentRow>>(args, 0), &arg::<Vec<String>>(args, 1), |row| row.id.as_str(), |row| row.available)),
            "setHarnessOn" => json!(agent_order::set_harness_on(&arg::<Vec<String>>(args, 0), &arg::<Vec<String>>(args, 1), str(args, 2), args[3].as_bool().unwrap()).unwrap_or_else(|| arg::<Vec<String>>(args, 1))),
            "harnessLine" => json!(agent_order::harness_line(&arg::<HarnessLineInput>(args, 0), args[1].as_bool().unwrap())),
            _ => return None,
        })
    });
}
