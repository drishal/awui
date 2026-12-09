//! `src/shared/desktop.ts` against `awui_view::desktop` and the existing `awui_proto::desktop` port.
mod common;
use awui_view::desktop::{self, DesktopNote, Probe, Target};
use common::{arg, check, num, str};
use serde_json::json;

#[test]
fn desktop_answers_as_the_web_does() {
    check("desktop", |fun, args| Some(match fun {
        "constants" => json!({"defaultPort": desktop::DEFAULT_PORT, "endpointFile": awui_proto::desktop::ENDPOINT_FILE, "portTries": desktop::PORT_TRIES}),
        "healthUrl" => json!(desktop::health_url(num(args, 0) as u16)),
        "planLaunch" => json!(desktop::plan_launch(&arg::<Vec<Probe>>(args, 0))),
        "portsFrom" => json!(desktop::ports_from(num(args, 0), args.get(1).and_then(serde_json::Value::as_f64))),
        "targetUrl" => json!(desktop::target_url(str(args, 0), &arg::<Target>(args, 1))),
        "noteTarget" => json!(desktop::note_target(&arg::<DesktopNote>(args, 0))),
        "titleCount" => json!(desktop::title_count(str(args, 0))),
        "expandHome" => json!(desktop::expand_home(str(args, 0), str(args, 1))),
        "targetFromLink" => json!(desktop::target_from_link(str(args, 0))),
        "parseBackground" => json!(desktop::parse_background(str(args, 0))),
        "parseNotes" => json!(desktop::parse_notes(str(args, 0))),
        // Already ported in awui-proto; this batch must not create a second implementation of those parsers.
        "parseEndpoint" => json!(awui_proto::desktop::parse_endpoint(str(args, 0)).map(|endpoint| json!({"port": endpoint.port, "host": endpoint.host, "pid": endpoint.pid}))),
        "parseHealth" => json!(awui_proto::desktop::parse_health(str(args, 0)).map(|health| json!({"ok": health.ok, "build": health.build}))),
        _ => return None,
    }))
}
