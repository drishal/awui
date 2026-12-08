//! `src/web/tabs.ts` against `awui_view::tabs`.
mod common;
use awui_view::tabs::{self, PlaceChatOptions, TabChatUpdate};
use common::{arg, check, str};
use serde_json::{Value, json};


#[test]
fn tabs_answers_as_the_web_does() {
    check("tabs", |fun, args| {
        let mut counter = if fun == "placeRoomTab" { args.get(3).and_then(Value::as_u64).unwrap_or(11) } else if fun == "placeChat" { args.get(3).or_else(|| args.get(2)).and_then(Value::as_u64).unwrap_or(5) } else { args.get(2).and_then(Value::as_u64).unwrap_or(5) };
        let now = 0;
        Some(match fun {
            "noTabs" => json!(tabs::no_tabs()),
            "draftTab" => {
                let mut out = json!(tabs::draft_tab(str(args, 0), str(args, 1)));
                out.as_object_mut().map(|object| object.remove("key"));
                out
            }
            "findTab" => json!(tabs::find_tab(&arg(args, 0), &arg(args, 1))),
            "findRoomTab" => json!(tabs::find_room_tab(&arg(args, 0), str(args, 1))),
            "placeTab" => json!(tabs::place_tab(&arg(args, 0), &arg(args, 1), args.get(2).and_then(|o| o.get("newTab")).and_then(Value::as_bool).unwrap_or(false), now, &mut counter)),
            "placeChat" => json!(tabs::place_chat(&arg(args, 0), &arg(args, 1), &args.get(2).filter(|value| value.is_object()).map(|_| arg::<PlaceChatOptions>(args, 2)).unwrap_or_default(), now, &mut counter)),
            "placeRoomTab" => json!(tabs::place_room_tab(&arg(args, 0), str(args, 1).into(), str(args, 2), now, &mut counter)),
            "syncRoomTitles" => {
                let rooms = arg::<Vec<RoomName>>(args, 1).into_iter().map(|room| (room.id, room.name)).collect::<Vec<_>>();
                json!(tabs::sync_room_titles(&arg(args, 0), &rooms))
            }
            "closeTab" => json!(tabs::close_tab(&arg(args, 0), args.get(1).and_then(Value::as_i64).unwrap())),
            "syncTab" => json!(tabs::sync_tab(&arg(args, 0), &arg::<TabChatUpdate>(args, 1))),
            "syncActive" => json!(tabs::sync_active(&arg(args, 0), args.get(1).filter(|v| !v.is_null()).map(|_| arg(args, 1)).as_ref())),
            "markUnread" => json!(tabs::mark_unread(&arg(args, 0), &arg::<Vec<String>>(args, 1))),
            "runningChats" => json!(tabs::running_chats(&arg::<Vec<Value>>(args, 0))),
            "loadTabs" => json!(tabs::load_tabs(&args[0])),
            "saveTabs" => tabs::save_tabs(&arg(args, 0)),
            _ => return None,
        })
    });
}

#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase")]
struct RoomName { id: String, name: String }
