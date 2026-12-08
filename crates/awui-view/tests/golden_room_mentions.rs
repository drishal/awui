//! `src/web/room-mentions.ts` against `awui_view::room_mentions`.
mod common;
use awui_view::room_mentions::{self, RoomMember};
use common::{arg, check, str};
use serde_json::json;

#[test]
fn room_mentions_answers_as_the_web_does() {
    check("room-mentions", |fun, args| {
        Some(match fun {
            "mentionRange" => json!(room_mentions::mention_range(str(args, 0), args.get(1).and_then(serde_json::Value::as_u64).unwrap_or(0) as usize)),
            "matchMembers" => json!(room_mentions::match_members(&arg::<Vec<RoomMember>>(args, 0), str(args, 1))),
            "insertMention" => json!(room_mentions::insert_mention(str(args, 0), &arg(args, 1), str(args, 2))),
            "mentionTokens" => json!(room_mentions::mention_tokens(str(args, 0))),
            "resolveMentions" => json!(room_mentions::resolve_mentions(str(args, 0), &arg::<Vec<RoomMember>>(args, 1))),
            "handleFrom" => json!(room_mentions::handle_from(str(args, 0))),
            _ => return None,
        })
    });
}
