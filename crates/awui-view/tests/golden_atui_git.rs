//! The terminal Git rows and navigation against the TypeScript's own golden cases.
mod common;
use awui_view::atui_git::*;
use common::check;

#[test]
fn terminal_rows_move_like_atui_does() {
    let files: awui_view::git_words::GitStatus = serde_json::from_value(serde_json::json!({
        "root":"/p", "branch":"main", "head":"abc12", "upstream":"origin/main", "ahead":1, "behind":0,
        "files":[
            {"path":"a.ts","staged":"modified","unstaged":"modified","added":2,"removed":1},
            {"path":"b.ts","staged":null,"unstaged":"untracked","added":null,"removed":null},
            {"path":"c.ts","staged":"conflict","unstaged":null,"added":null,"removed":null}
        ],
        "counts":{"staged":1,"changed":1,"untracked":1,"conflicts":1}
    })).unwrap();
    check("atui-git", |fun, args| {
        let input = args.get(0).and_then(|value| value.as_array());
        // Navigation receives whole row lists; the two row-word helpers receive one row.
        let rows = match args.get(0) {
            Some(value) if value.get("kind").is_some() => vec![serde_json::from_value::<GitRow>(value.clone()).unwrap()],
            Some(value) if value.get(0).is_some_and(|row| row.get("kind").is_some()) => {
                let deser = |row: &serde_json::Value| if row["kind"] == "group" { GitRow { group: row["group"].as_str().unwrap().to_string(), entry: None } } else { serde_json::from_value::<GitRow>(serde_json::json!({"group":row["group"],"entry":row["entry"]})).unwrap() };
                if fun == "firstStop" { git_rows(&files) } else { input.unwrap().iter().map(deser).collect() }
            }
            _ => Vec::new(),
        };
        let index = args.get(1).and_then(|arg| arg.as_i64()).unwrap_or(0) as isize;
        let by = args.get(2).and_then(|arg| arg.as_i64()).unwrap_or(0) as i32;
        Some(match fun {
            "firstStop" => serde_json::json!(first_stop(&rows)),
            "settleCursor" => serde_json::json!(settle_cursor(&rows, index)),
            "moveCursor" => serde_json::json!(move_cursor(&rows, index, by)),
            "moveGroup" => serde_json::json!(move_group(&rows, index, by)),
            "rowWords" => {
                let (letter, path, added, removed, note) = row_words(rows[index as usize].entry.as_ref().unwrap());
                serde_json::json!({"letter":letter.to_string(),"path":path,"added":added,"removed":removed,"note":note})
            }
            "rowPaths" => serde_json::json!([rows[index as usize].entry.as_ref().unwrap().file.path]),
            _ => return None,
        })
    });
}
