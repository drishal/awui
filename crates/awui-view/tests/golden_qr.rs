//! `src/shared/qr.ts` against `awui_view::qr`.
mod common;
use awui_view::qr::{self, QrEcc};
use common::{arg, check, str};
use serde_json::{json, Value};

fn ecc(args: &[Value], at: usize) -> Option<QrEcc> { args.get(at).and_then(Value::as_object).and_then(|options| options.get("ecc")).and_then(Value::as_str).map(|value| match value { "L" => QrEcc::L, "Q" => QrEcc::Q, "H" => QrEcc::H, _ => QrEcc::M }) }
fn quiet(args: &[Value]) -> Option<usize> { args.get(1).and_then(Value::as_object).and_then(|options| options.get("quiet")).and_then(Value::as_u64).map(|value| value as usize) }

#[test]
fn qr_answers_as_the_web_does() {
    check("qr", |fun, args| Some(match fun {
        "encodeQr" => match qr::encode_qr(str(args, 0), ecc(args, 1)) { Ok(matrix) => json!(matrix), Err(error) => json!({"error": error}) },
        "formatBits" => json!(qr::format_bits(match str(args, 0) { "L" => QrEcc::L, "M" => QrEcc::M, "Q" => QrEcc::Q, _ => QrEcc::H }, args[1].as_u64().unwrap() as u32)),
        "versionBits" => json!(qr::version_bits(args[0].as_u64().unwrap() as u32)),
        "reedSolomon" => {
            let data: Vec<u8> = arg::<Vec<u16>>(args, 0).into_iter().map(|value| value as u8).collect();
            json!(qr::reed_solomon(&data, args[1].as_u64().unwrap() as usize))
        }
        "qrToTerminal" => json!(qr::qr_to_terminal(&arg::<Vec<Vec<bool>>>(args, 0), quiet(args))),
        "qrToSvg" => {
            let options = args.get(1).and_then(Value::as_object);
            let scale = options.and_then(|options| options.get("scale")).and_then(Value::as_u64).map(|value| value as usize);
            json!(qr::qr_to_svg(&arg::<Vec<Vec<bool>>>(args, 0), scale, quiet(args)))
        }
        _ => return None,
    }));
}
