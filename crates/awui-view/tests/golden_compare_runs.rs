//! `src/web/compare-runs.ts` against `awui_view::compare_runs`.
mod common;
use awui_client::ModelCatalog;
use awui_view::compare_runs::{self as runs, Catalogs, CompareRun};
use common::{arg, check};
use serde_json::{Value, json};

#[test]
fn compare_runs_answer_as_the_web_does() {
    check("compare-runs", |fun, args| {
        let catalog = |i| arg::<Option<ModelCatalog>>(args, i);
        Some(match fun {
            "firstRuns" => {
                let own: Value = arg(args, 1);
                json!(runs::first_runs(&arg::<Vec<String>>(args, 0), own["harnessId"].as_str(), own["model"].as_str()))
            }
            "addRun" => {
                let mut list: Vec<CompareRun> = arg(args, 0);
                runs::add_run(&mut list);
                json!(list)
            }
            "removeRun" => {
                let mut list: Vec<CompareRun> = arg(args, 0);
                runs::remove_run(&mut list, arg(args, 1));
                json!(list)
            }
            "settleRun" => {
                let mut run: CompareRun = arg(args, 0);
                runs::settle_run(&mut run, catalog(1).as_ref());
                json!(run)
            }
            "pickAgent" => {
                let mut run: CompareRun = arg(args, 0);
                runs::pick_agent(&mut run, &arg::<String>(args, 1), &arg::<Catalogs>(args, 2));
                json!(run)
            }
            "pickModel" => {
                let mut run: CompareRun = arg(args, 0);
                runs::pick_model(&mut run, &arg::<String>(args, 1), catalog(2).as_ref());
                json!(run)
            }
            "runChoices" => json!(runs::run_choices(&arg::<Vec<CompareRun>>(args, 0))),
            _ => return None,
        })
    });
}
