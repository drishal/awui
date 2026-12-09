//! The data-only half of `src/web/images.ts` against `awui_view::images`.
mod common;
use awui_view::images as images;
use common::{arg, check, num};
use serde_json::{json, Value};

fn attachment(args: &[Value]) -> images::ImageAttachment { arg(args, 0) }

#[test]
fn image_data_answers_as_the_web_does() {
    check("images", |fun, args| Some(match fun {
        "imageFiles" => {
            let picked = images::image_files(arg::<Option<Vec<images::ImageFile>>>(args, 0).as_deref());
            let fields = picked.iter().map(|file| serde_json::to_value(file).unwrap()).collect::<Vec<_>>();
            json!(fields)
        },
        "dataUrl" => json!(images::data_url(&attachment(args))),
        "pendingImage" => {
            let supplied = num(args, 1);
            let mut ids = images::PendingImageIds::from_next(supplied);
            let image = &args[0];
            json!(images::pending_image(&attachment(args), image["width"].as_f64(), image["height"].as_f64(), &mut ids))
        }
        _ => return None,
    }));
}
