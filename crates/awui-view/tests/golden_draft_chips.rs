//! `src/web/draft-chips.ts` against `awui_view::draft_chips`.
mod common;
use awui_view::draft_chips as d;
use common::{arg, check, num, str};
use serde_json::{json, Value};

#[test]
fn draft_chips_answer_as_the_web_does() {
    check("draft-chips", |fun, args| Some(match fun {
        "imageRef" => json!(d::image_ref(num(args, 0) as usize)),
        "linesLabel" => { let value: Value = args[0].clone(); json!(d::lines_label(value["line"].as_u64(), value["end"].as_u64())) }
        "draftPieces" => json!(d::draft_pieces(str(args, 0), args.get(1).and_then(Value::as_u64).map(|n| n as usize), &arg::<Vec<awui_view::paste_ranges::PasteRange>>(args, 2), &arg::<Vec<d::ImageRefRange>>(args, 3))),
        "chipLabel" => json!(d::chip_label(&arg(args, 0), &arg::<Vec<d::DraftPiece>>(args, 1))),
        "labels" => json!(arg::<Vec<(d::DraftPiece, Vec<d::DraftPiece>)>>(args, 0).iter().map(|(piece, before)| d::chip_label(piece, before)).collect::<Vec<_>>()),
        "withoutPiece" => json!(d::without_piece(str(args, 0), &arg(args, 1))),
        _ => return None,
    }));
}
