//! `src/web/prompt-blanks.ts` against `awui_view::prompt_blanks`.
mod common;
use awui_view::prompt_blanks::{self, SavedPrompt};
use common::{arg, check, num, str};
use serde_json::json;

#[test]
fn prompt_blanks_answers_as_the_web_does() {
    check("prompt-blanks", |fun, args| {
        Some(match fun {
            "blanks" => json!(prompt_blanks::blanks(str(args, 0))),
            "nextBlank" => json!(prompt_blanks::next_blank(str(args, 0), num(args, 1) as usize, args[2].as_bool().unwrap_or(false))),
            "matchPrompts" => {
                let prompts: Vec<SavedPrompt> = arg(args, 0);
                let refs = prompts.iter().collect::<Vec<_>>();
                json!(prompt_blanks::match_prompts(&refs, str(args, 1)))
            }
            "promptGist" => json!(prompt_blanks::prompt_gist(&arg(args, 0))),
            _ => return None,
        })
    });
}
