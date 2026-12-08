//! `src/shared/git-words.ts` against `awui_view::git_words`.
mod common;
use awui_view::git_words::{self, GitCounts, GitFile, GitFileState};
use common::{arg, check, num, str};
use serde_json::json;

#[test]
fn git_words_answer_as_the_web_does() {
    check("git-words", |fun, args| {
        Some(match fun {
            "stateLetter" => json!(git_words::state_letter(arg::<GitFileState>(args, 0))),
            "stateTone" => json!(git_words::state_tone(arg::<GitFileState>(args, 0))),
            "groupFiles" => json!(git_words::group_files(&arg::<Vec<GitFile>>(args, 0))),
            "operationLabel" => json!(git_words::operation_label(str(args, 0))),
            "branchWords" => json!(git_words::branch_words(args[0]["branch"].as_str(), args[0]["head"].as_str())),
            "syncWordsOf" => json!(git_words::sync_words_of(args[0]["upstream"].as_str().filter(|upstream| !upstream.is_empty()), args[0]["ahead"].as_f64().unwrap(), args[0]["behind"].as_f64().unwrap())),
            "countsLine" => {
                let value = &args[0];
                let counts: GitCounts = serde_json::from_value(value["counts"].clone()).unwrap();
                json!(git_words::counts_line(value["files"].as_array().map_or(0, Vec::len), counts))
            }
            "commitWords" => {
                let commit = &args[0];
                json!(git_words::commit_words(commit["subject"].as_str().unwrap(), commit["author"].as_str().unwrap(), commit["at"].as_f64().unwrap(), num(args, 1), str(args, 2)))
            }
            _ => return None,
        })
    });
}
