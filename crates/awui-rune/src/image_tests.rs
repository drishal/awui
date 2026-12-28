//! Proof for the picture store (`image_store.rs`): the fetch, the bounds, the losing cases, and the
//! thumbnails and viewer the transcript and composer draw from it. A loopback fixture is the server:
//! it answers the real `GET /api/images/<id>` route with real encoded bytes, and records every path it
//! was asked for, so a thumbnail can only come from a request the test can see.
use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::mpsc::{Receiver, Sender};

use crate::image_store;
#[cfg(test)]
use crate::image_store::{Load, Picture, Store};

/// A real PNG of `width × height`, encoded by the same crate that decodes it in `image_store`.
fn png(width: u32, height: u32) -> Vec<u8> {
    let mut bytes = Vec::new();
    {
        let mut encoder = png::Encoder::new(std::io::Cursor::new(&mut bytes), width, height);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        let mut writer = encoder.write_header().expect("png header");
        let pixels = vec![200_u8; (width as usize) * (height as usize) * 4];
        writer.write_image_data(&pixels).expect("png data");
    }
    bytes
}

/// The same 2×2 picture in each format a prompt may carry.
fn encoded(format: image::ImageFormat) -> Vec<u8> {
    let pixels = vec![120_u8; 2 * 2 * 4];
    let image = image::RgbaImage::from_raw(2, 2, pixels).expect("2×2 rgba");
    let mut bytes = std::io::Cursor::new(Vec::new());
    image::DynamicImage::ImageRgba8(image).write_to(&mut bytes, format).unwrap_or_else(|error| panic!("{format:?} encode: {error}"));
    bytes.into_inner()
}

fn request(socket: &mut std::net::TcpStream) -> String {
    socket.set_read_timeout(Some(std::time::Duration::from_secs(5))).unwrap();
    let mut bytes = Vec::new();
    let mut buffer = [0; 2048];
    let expected = loop {
        let Ok(count) = socket.read(&mut buffer) else { return String::from_utf8_lossy(&bytes).into_owned() };
        if count == 0 { return String::from_utf8_lossy(&bytes).into_owned(); }
        bytes.extend_from_slice(&buffer[..count]);
        let Some(split) = bytes.windows(4).position(|window| window == b"\r\n\r\n").map(|at| at + 4) else { continue };
        let headers = String::from_utf8_lossy(&bytes[..split]).into_owned();
        let length = headers.lines().find_map(|line| {
            let (name, value) = line.split_once(':')?;
            name.eq_ignore_ascii_case("content-length").then(|| value.trim().parse::<usize>().unwrap_or(0))
        }).unwrap_or(0);
        break split + length;
    };
    while bytes.len() < expected {
        let Ok(count) = socket.read(&mut buffer) else { break };
        if count == 0 { break; }
        bytes.extend_from_slice(&buffer[..count]);
    }
    String::from_utf8_lossy(&bytes).into_owned()
}

/// A stand-in server: every request's first line reaches `seen`, and the picture routes answer real
/// bytes while anything else is the 404 the server gives for an image it no longer holds.
fn serve(listener: TcpListener, count: usize) -> (Receiver<String>, std::thread::JoinHandle<()>) {
    let (tx, rx): (Sender<String>, Receiver<String>) = std::sync::mpsc::channel();
    listener.set_nonblocking(true).unwrap();
    let handle = std::thread::spawn(move || {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        let mut served = 0;
        while served < count && std::time::Instant::now() < deadline {
            let Ok((mut socket, _)) = listener.accept() else {
                std::thread::sleep(std::time::Duration::from_millis(2));
                continue;
            };
            socket.set_nonblocking(false).unwrap();
            let text = request(&mut socket);
            let line = text.lines().next().unwrap_or_default().to_string();
            let path = line.split(' ').nth(1).unwrap_or_default().to_string();
            let (status, mime, payload) = match path.as_str() {
                "/api/images/pic-a" => ("200 OK", "image/png", png(2, 2)),
                "/api/images/pic-b" => ("200 OK", "image/png", png(1, 1)),
                _ => ("404 Not Found", "application/json", b"{\"error\":\"not found\"}".to_vec()),
            };
            let _ = write!(socket, "HTTP/1.1 {status}\r\nContent-Type: {mime}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", payload.len());
            let _ = socket.write_all(&payload);
            let _ = tx.send(format!("{line}\n{text}"));
            served += 1;
        }
    });
    (rx, handle)
}

/// The chat the transcript draws: one prompt carrying three pictures (and a fourth the server keeps
/// out of the list), a call whose result carried one, and the answer.
fn chat_value() -> serde_json::Value {
    serde_json::json!({
        "chatId": "chat-images", "harnessId": "fake", "status": "idle", "title": "Pictures",
        "items": [
            {"kind":"user","id":"u1","text":"look at these","at":1766000000000.0,
             "images":[{"id":"pic-a","mimeType":"image/png"},{"id":"pic-b","mimeType":"image/png"},{"id":"pic-c","mimeType":"image/png"}],
             "imageCount":4.0},
            {"kind":"tool","id":"t1","name":"read","args":"{\"path\":\"shot.png\"}","status":"done","output":"Read image file shot.png","truncated":false,"category":"read","summary":"","paths":[],
             "images":[{"id":"pic-b","mimeType":"image/png"},{"id":"gone","mimeType":"image/png"}]},
            {"kind":"assistant","id":"a1","text":"Those are pictures.","thinking":"","streaming":false}
        ],
        "pending": [], "config": {}, "capabilities": {"supportsRewind": true}, "checkpoints": [1],
        "workspace": {"id":"ws","path":"/tmp/awui-images","name":"images"}
    })
}

fn state(base: &str) -> crate::State {
    let mut s = crate::State::new();
    s.session = Some(awui_view::session::Session::recorded(base, "chat-images", chat_value()));
    // Settings and theme reads belong to other lanes' fixtures; this one talks only about pictures.
    s.settings_kicked = true;
    s.apply_session();
    s
}

// ---- the store's own bounds ----

#[test]
fn the_store_keeps_its_count_and_forgets_the_oldest() {
    let mut store = Store::default();
    for index in 0..image_store::MAX_ENTRIES + 4 {
        store.admit(&format!("k{index}"), Picture::rgba(1, 1, vec![0, 0, 0, 255]));
    }
    assert!(store.picture("k0").is_none(), "the oldest picture left the budget");
    assert!(store.picture(&format!("k{}", image_store::MAX_ENTRIES + 3)).is_some(), "the newest is kept");
    let kept = (0..image_store::MAX_ENTRIES + 4).filter(|index| store.picture(&format!("k{index}")).is_some()).count();
    assert_eq!(kept, image_store::MAX_ENTRIES);
}

#[test]
fn the_store_keeps_its_byte_budget() {
    let mut store = Store::default();
    // The pixels are 1×1; only the size bookkeeping is under test here, and the real decoded sizes
    // are what the loopback fixture below proves.
    let each = (image_store::MAX_BYTES / 6) as u64;
    for index in 0..8 {
        store.admit(&format!("big{index}"), Picture { bytes: each, ..Picture::rgba(1, 1, vec![0, 0, 0, 255]) });
    }
    let kept = (0..8).filter(|index| store.picture(&format!("big{index}")).is_some()).count();
    assert!(kept >= 5 && kept < 8, "the byte budget evicted the oldest, keeping {kept}");
    assert!(store.picture("big0").is_none(), "the oldest picture is the one that goes");
    assert_eq!(store.size("big0"), Some((1, 1)), "its size stays, so its tile keeps its place");
}

// ---- the decode bounds ----

#[test]
fn every_prompt_picture_format_decodes_and_a_long_side_is_scaled_down() {
    for format in [image::ImageFormat::Png, image::ImageFormat::Jpeg, image::ImageFormat::Gif, image::ImageFormat::WebP] {
        let picture = image_store::decode(&encoded(format)).unwrap_or_else(|error| panic!("{format:?}: {error}"));
        assert_eq!((picture.width, picture.height), (2, 2), "{format:?}");
    }
    // 4096 px on the long side is over the kept side, so the store holds a scaled copy under the
    // picture's own size, and the copy's bytes are what the budget charges.
    let wide = image_store::decode(&png(4096, 4)).expect("a wide picture decodes");
    assert_eq!((wide.width, wide.height), (4096, 4));
    assert_eq!(wide.pixels.size(), (image_store::MAX_SIDE, 2));
    assert_eq!(wide.bytes, u64::from(image_store::MAX_SIDE) * 2 * 4);
}

#[test]
fn a_header_that_declares_too_many_pixels_is_refused_before_decoding() {
    // A real 1×1 PNG whose IHDR is rewritten to declare 60000×60000: the header parses, the
    // declared pixels are past the store's budget, and nothing is allocated to find that out.
    let mut bytes = png(1, 1);
    bytes[16..20].copy_from_slice(&60_000_u32.to_be_bytes());
    bytes[20..24].copy_from_slice(&60_000_u32.to_be_bytes());
    let crc = png_crc32(&bytes[12..29]);
    bytes[29..33].copy_from_slice(&crc.to_be_bytes());
    let error = image_store::decode(&bytes).expect_err("a 60000×60000 picture is not drawn");
    assert!(error.contains("too large"), "{error}");
}

fn png_crc32(bytes: &[u8]) -> u32 {
    let mut crc = 0xffff_ffff_u32;
    for byte in bytes {
        crc ^= u32::from(*byte);
        for _ in 0..8 { crc = if crc & 1 == 1 { 0xedb8_8320 ^ (crc >> 1) } else { crc >> 1 }; }
    }
    !crc
}

// ---- the transcript ----

#[test]
fn the_transcript_fetches_its_pictures_by_server_id_and_a_404_leaves_no_thumbnail() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let (seen, server) = serve(listener, 4);
    let s = state(&base);
    let mut rt = rune::Runtime::new(s, crate::view, (1280.0, 900.0), rune::Env::new(true, 1.0));
    rt.frame(0.0);
    for step in 0..600 {
        rt.update(|s, _tx| { s.now = step as f64 / 60.0; crate::image_store::tick(s); });
        rt.frame(1.0 / 60.0);
        if !rt.state.images.any_loading() && rt.state.images.picture(&image_store::key("pic-a")).is_some() { break; }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    assert!(rt.state.images.picture(&image_store::key("pic-a")).is_some(), "the server's picture decoded");
    assert_eq!(rt.state.images.picture(&image_store::key("pic-a")).map(|p| (p.width, p.height)), Some((2, 2)));
    assert!(matches!(rt.state.images.state(&image_store::key("pic-c")), Some(Load::Lost)), "an id the server no longer holds is lost, not drawn");
    assert!(rt.elements().iter().any(|e| e.key.as_deref() == Some("sent-images-u1")), "the prompt's strip is drawn");
    assert_eq!(rt.find_all_by_role("button", "View image #1").len(), 1, "the prompt's first picture");
    assert_eq!(rt.find_all_by_role("button", "View image #2").len(), 1, "the prompt's second picture");
    assert_eq!(rt.find_all_by_role("button", "View image #3").len(), 0, "the 404 picture has no thumbnail");
    assert!(rt.elements().iter().any(|e| e.text.as_deref() == Some("+1 more")), "the count line says what the server no longer lists");
    assert!(rt.elements().iter().any(|e| e.text.as_deref() == Some("2×2")), "the label carries the picture's size");
    // The call's own result pictures: the one the server holds is drawn in the opened row, the
    // lost one leaves nothing behind, and the call's words stay exactly as the web's 404 case
    // leaves them.
    rt.state.open.insert("proc-process-u1-0".into());
    rt.state.open.insert("call-t1".into());
    rt.update(|s, _tx| { s.now = 5.0; crate::image_store::tick(s); });
    for _ in 0..6 { rt.frame(1.0 / 60.0); }
    assert_eq!(rt.find_all_by_role("button", "View image #1").len(), 2, "the prompt's first picture and the call's own");
    assert_eq!(rt.find_all_by_role("button", "View image #2").len(), 1, "the call's lost second picture is not a control");
    assert!(rt.elements().iter().any(|e| e.key.as_deref() == Some("sent-images-call-t1")), "the call's strip draws the picture it has");
    assert!(rt.elements().iter().any(|e| e.text.as_deref().is_some_and(|text| text.contains("shot.png"))), "the call still says what it read");
    // The requests are the server's own route, one per named id, and nothing else was asked for.
    server.join().unwrap();
    let mut lines: Vec<String> = Vec::new();
    while let Ok(entry) = seen.try_recv() { lines.push(entry.lines().next().unwrap_or_default().to_string()); }
    let mut paths: Vec<&str> = lines.iter().map(|line| line.split(' ').nth(1).unwrap_or_default()).collect();
    paths.sort_unstable();
    assert_eq!(paths, ["/api/images/gone", "/api/images/pic-a", "/api/images/pic-b", "/api/images/pic-c"]);
    assert!(lines.iter().all(|line| line.starts_with("GET ")), "{lines:?}");
}

#[test]
fn the_viewer_steps_with_the_arrows_and_closes_on_escape() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let (seen, server) = serve(listener, 0);
    let mut s = state(&base);
    // The pictures are already in the store: the viewer is its own proof, not a second fetch, and
    // the stand-in server serves nothing at all.
    s.images.admit(&image_store::key("pic-a"), Picture::rgba(2, 2, vec![10; 16]));
    s.images.admit(&image_store::key("pic-b"), Picture::rgba(1, 1, vec![20; 4]));
    s.images.admit(&image_store::key("pic-c"), Picture::rgba(1, 1, vec![30; 4]));
    let mut rt = rune::Runtime::new(s, crate::view, (1280.0, 900.0), rune::Env::new(true, 1.0));
    rt.frame(0.0);
    rt.click("sent-image-u1-0");
    rt.frame(1.0 / 60.0);
    assert_eq!(rt.state.image_viewer.as_ref().map(|view| view.index), Some(0));
    assert_eq!(rt.find_all_by_role("button", "Close").len(), 1);
    assert!(rt.elements().iter().any(|e| e.text.as_deref() == Some("1 of 3")));
    assert!(rt.elements().iter().any(|e| e.text.as_deref() == Some("#1")));
    rt.key(rune::KeyEvent { key: rune::Key::Right, mods: rune::Mods::default() });
    rt.frame(1.0 / 60.0);
    assert_eq!(rt.state.image_viewer.as_ref().map(|view| view.index), Some(1));
    assert!(rt.elements().iter().any(|e| e.text.as_deref() == Some("2 of 3")));
    // The end wraps, as the web's `(i + by + length) % length` does.
    rt.key(rune::KeyEvent { key: rune::Key::Right, mods: rune::Mods::default() });
    rt.key(rune::KeyEvent { key: rune::Key::Right, mods: rune::Mods::default() });
    rt.frame(1.0 / 60.0);
    assert_eq!(rt.state.image_viewer.as_ref().map(|view| view.index), Some(0));
    rt.key(rune::KeyEvent { key: rune::Key::Left, mods: rune::Mods::default() });
    rt.frame(1.0 / 60.0);
    assert_eq!(rt.state.image_viewer.as_ref().map(|view| view.index), Some(2));
    rt.key(rune::KeyEvent { key: rune::Key::Escape, mods: rune::Mods::default() });
    rt.frame(1.0 / 60.0);
    assert!(rt.state.image_viewer.is_none(), "Escape closes the viewer");
    assert_eq!(rt.find_all_by_role("button", "Close").len(), 0);
    // No picture was asked for: the store already had them, and the transcript's own ids were
    // already known (the fixture answers the four it may ask for).
    for _ in 0..12 { rt.update(|s, _tx| { s.now = 9.0; crate::image_store::tick(s); }); rt.frame(1.0 / 60.0); }
    drop(seen);
    server.join().unwrap();
}

#[test]
fn retry_and_edit_carry_the_prompts_pictures_back_to_the_server() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let (seen, server) = serve(listener, 1);
    let mut s = state(&base);
    s.images.admit(&image_store::key("pic-a"), Picture::rgba(1, 1, vec![0; 4]));
    s.rerun_prompt("u1", "look at these again".into(), false);
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    while std::time::Instant::now() < deadline {
        s.receive_rerun();
        if s.transcript.busy.is_none() { break; }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    let entry = seen.recv_timeout(std::time::Duration::from_secs(5)).expect("the rerun reached the server");
    server.join().unwrap();
    let body = entry.split("\r\n\r\n").nth(1).unwrap_or_default();
    assert!(entry.starts_with("POST /api/chats/chat-images/rewind "), "{entry}");
    let sent: serde_json::Value = serde_json::from_str(body).expect("the rerun body is JSON");
    assert_eq!(sent.get("text").and_then(|text| text.as_str()), Some("look at these again"));
    let ids: Vec<&str> = sent.get("images").and_then(|images| images.as_array()).into_iter().flatten().filter_map(|image| image.get("id").and_then(|id| id.as_str())).collect();
    assert_eq!(ids, ["pic-a", "pic-b", "pic-c"], "the edited prompt keeps its pictures, lost or not");
}

#[test]
fn the_composer_draws_its_attached_pictures_and_opens_them() {
    let mut s = crate::State::new();
    crate::composer_images::add_image_from_bytes(&mut s, "image/png", &png(2, 2), Some(2.0), Some(2.0));
    let mut rt = rune::Runtime::new(s, crate::view, (1280.0, 900.0), rune::Env::new(true, 1.0));
    rt.frame(0.0);
    let pending = image_store::pending_key(1.0);
    for step in 0..600 {
        rt.update(|s, _tx| { s.now = step as f64 / 60.0; crate::image_store::tick(s); });
        rt.frame(1.0 / 60.0);
        if rt.state.images.picture(&pending).is_some() { break; }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    assert!(rt.state.images.picture(&pending).is_some(), "the attached bytes decoded without a server id");
    assert_eq!(rt.state.images.picture(&pending).map(|p| (p.width, p.height)), Some((2, 2)));
    // The chip is the web's `.composer-image` tile: the picture, its `#N` and size, and its ×.
    assert_eq!(rt.find_all_by_role("button", "View image #1").len(), 1);
    assert!(rt.elements().iter().any(|e| e.text.as_deref() == Some("#1")));
    assert!(rt.elements().iter().any(|e| e.text.as_deref() == Some("2×2")));
    assert_eq!(rt.find_all_by_role("button", "Remove image #1").len(), 1);
    rt.click("image-chip-1-face");
    rt.frame(1.0 / 60.0);
    assert!(rt.state.image_viewer.is_some(), "the composer's picture opens the same viewer");
    assert_eq!(rt.find_all_by_role("dialog", "Image #1").len(), 1);
    rt.key(rune::KeyEvent { key: rune::Key::Escape, mods: rune::Mods::default() });
    rt.frame(1.0 / 60.0);
    assert!(rt.state.image_viewer.is_none());
    // Removing the chip drops the token and the pending picture together, as the web's × does.
    rt.click_by_role("button", "Remove image #1");
    rt.frame(1.0 / 60.0);
    assert!(rt.state.composer.images.is_empty());
    assert_eq!(rt.find_all_by_role("button", "View image #1").len(), 0);
}


#[test]
fn a_text_only_models_image_chip_says_it_goes_as_a_file() {
    let mut s = crate::State::new();
    s.session = Some(crate::session::Session::recorded("http://127.0.0.1:1", "blind", serde_json::json!({
        "chatId":"blind", "harnessId":"fake", "status":"idle", "items":[], "pending":[],
        "workspace":{"id":"ws","path":"/tmp/ws","name":"demo"},
        "config":{"model":"zeta/text","models":[{"key":"zeta/text","provider":"zeta","id":"text","name":"Text only","vision":false}]}
    })));
    crate::composer_images::add_image_from_bytes(&mut s, "image/png", &png(2, 2), Some(2.0), Some(2.0));
    let mut rt = rune::Runtime::new(s, crate::view, (1280.0, 900.0), rune::Env::new(true, 1.0));
    rt.frame(0.0);
    assert!(rt.find_all_by_role("button", "View image #1. Sent as a file: this model can't see images").len() == 1);
    assert_eq!(rt.elements().iter().filter(|element| element.text.as_deref() == Some("Sent as a file: this model can't see images")).count(), 1, "the status line says it once, above the input");
    let note = rt.elements().into_iter().find(|element| element.key.as_deref() == Some("image-file-only-note")).expect("status note above input");
    let input = rt.elements().into_iter().find(|element| element.key.as_deref() == Some("composer-input")).expect("composer input");
    assert!(note.rect[1] + note.rect[3] <= input.rect[1] + 0.5, "the file-only note {:?} sits above the input {:?}", note.rect, input.rect);

    rt.update(|s, _| {
        s.session.as_mut().unwrap().value["config"] = serde_json::json!({"model":"zeta/unknown","models":[{"key":"zeta/unknown","provider":"zeta","id":"unknown","name":"Unknown"}]});
    });
    rt.frame(0.0);
    assert_eq!(rt.find_all_by_role("button", "View image #1").len(), 1, "unknown capability retains inline images");
    assert!(rt.elements().iter().all(|element| element.text.as_deref() != Some("Sent as a file: this model can't see images")));
}

#[test]
fn viewer_pins_close_top_right_centers_stage_and_bolds_image_tags() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let (_seen, server) = serve(listener, 0);
    let mut s = state(&base);
    s.images.admit(&image_store::key("pic-a"), Picture::rgba(640, 400, vec![10; 640 * 400 * 4]));
    s.images.admit(&image_store::key("pic-b"), Picture::rgba(320, 320, vec![20; 320 * 320 * 4]));
    let mut rt = rune::Runtime::new(s, crate::view, (1280.0, 800.0), rune::Env::new(true, 1.0));
    rt.frame(0.0);
    // Thumbnail `#1` label is bold 700.
    let thumb_tag = rt.elements().into_iter().find(|e| e.text.as_deref() == Some("#1")).expect("thumb tag");
    assert_eq!(thumb_tag.text_style.as_ref().map(|st| st.weight), Some(700.0), "thumbnail tag #1 is bold");
    rt.click("sent-image-u1-0");
    rt.frame(1.0 / 60.0);
    let elements = rt.elements();
    let close = elements.iter().find(|e| e.key.as_deref() == Some("image-viewer-close")).expect("close button");
    assert!((close.rect[1] - 14.0).abs() <= 0.5, "close pinned 14 px from top: {:?}", close.rect);
    assert!((close.rect[0] + close.rect[2] - (1280.0 - 14.0)).abs() <= 0.5, "close pinned 14 px from right: {:?}", close.rect);
    let stage = elements.iter().find(|e| e.key.as_deref() == Some("image-viewer-stage")).expect("viewer stage");
    let caption = elements.iter().find(|e| e.key.as_deref() == Some("image-viewer-caption")).expect("viewer caption");
    let group_center_y = (stage.rect[1] + caption.rect[1] + caption.rect[3]) / 2.0;
    assert!((group_center_y - 400.0).abs() <= 2.0, "stage+caption centred vertically without close pushing them down: {group_center_y}");
    let caption_tag = elements.iter().filter(|e| e.text.as_deref() == Some("#1")).last().expect("viewer caption tag");
    assert_eq!(caption_tag.text_style.as_ref().map(|st| (st.size, st.weight)), Some((12.0, 700.0)), "caption #1 is 12px bold");
    server.join().unwrap();
}

// ---- the workers and the two copies ----

/// Run the window's clock until `done` says so.
fn until(rt: &mut rune::Runtime<crate::State>, what: &str, done: impl Fn(&Store) -> bool) {
    let start = std::time::Instant::now();
    while !done(&rt.state.images) {
        assert!(start.elapsed() < std::time::Duration::from_secs(20), "never: {what}");
        rt.update(|s, _tx| { crate::image_store::tick(s); });
        rt.frame(1.0 / 60.0);
        std::thread::sleep(std::time::Duration::from_millis(3));
    }
}

#[test]
fn a_chat_opens_newest_picture_first_on_four_workers() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let client = awui_client::Client::new(&format!("http://{}", listener.local_addr().unwrap())).unwrap();
    let (now, most) = (std::sync::Arc::new(AtomicUsize::new(0)), std::sync::Arc::new(AtomicUsize::new(0)));
    let order = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let (counts, seen) = ((now, most.clone()), order.clone());
    // No answer goes out before every picture has been asked for, so what waits is the whole list, however slow this thread is.
    let asked = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let answers = asked.clone();
    std::thread::spawn(move || for socket in listener.incoming().flatten() {
        let ((now, most), seen, answers) = (counts.clone(), seen.clone(), answers.clone());
        std::thread::spawn(move || {
            let mut socket = socket;
            most.fetch_max(now.fetch_add(1, Ordering::SeqCst) + 1, Ordering::SeqCst);
            let mut head = [0; 2048];
            let read = socket.read(&mut head).unwrap_or(0);
            seen.lock().unwrap().push(String::from_utf8_lossy(&head[..read]).split(' ').nth(1).unwrap_or_default().to_string());
            while !answers.load(Ordering::SeqCst) { std::thread::sleep(std::time::Duration::from_millis(1)); }
            std::thread::sleep(std::time::Duration::from_millis(40));
            now.fetch_sub(1, Ordering::SeqCst);
            let body = png(2, 2);
            let _ = socket.write_all(format!("HTTP/1.1 200 OK\r\nContent-Type: image/png\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len()).as_bytes()).and_then(|()| socket.write_all(&body));
        });
    });
    let mut store = Store::default();
    let start = std::time::Instant::now();
    for index in 0..20 {
        // The oldest four fill the workers before the rest are asked for.
        while index == image_store::WORKERS && order.lock().unwrap().len() < index {
            assert!(start.elapsed() < std::time::Duration::from_secs(10), "the workers never started");
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        store.request(&format!("id:{index}"), image_store::Source::Server { client: client.clone(), id: index.to_string() });
    }
    asked.store(true, Ordering::SeqCst);
    while store.any_loading() {
        assert!(start.elapsed() < std::time::Duration::from_secs(10), "the pictures never came");
        store.drain();
        std::thread::sleep(std::time::Duration::from_millis(3));
    }
    assert!((0..20).all(|index| store.picture(&format!("id:{index}")).is_some()));
    assert!(most.load(Ordering::SeqCst) <= image_store::WORKERS, "{} at once", most.load(Ordering::SeqCst));
    // The first four were taken while the list was still being asked for; of the rest, the newest went first.
    let order = order.lock().unwrap();
    assert!(order.iter().position(|path| path.ends_with("/19")) < order.iter().position(|path| path.ends_with("/10")), "{order:?}");
}

#[test]
fn a_tile_keeps_a_small_copy_the_viewer_asks_for_the_sharp_one_and_a_dropped_picture_comes_back() {
    let mut s = crate::State::new();
    crate::composer_images::add_image_from_bytes(&mut s, "image/png", &png(1800, 900), Some(1800.0), Some(900.0));
    let mut rt = rune::Runtime::new(s, crate::view, (1280.0, 900.0), rune::Env::new(true, 1.0));
    rt.frame(0.0);
    let (tile, sharp) = (image_store::pending_key(1.0), format!("sharp:{}", image_store::pending_key(1.0)));
    until(&mut rt, "the tile's copy", |images| images.picture(&tile).is_some());
    assert_eq!(rt.state.images.picture(&tile).map(|p| p.pixels.size()), Some((image_store::TILE_SIDE, 480)));
    rt.frame(1.0 / 60.0);
    assert!(rt.elements().iter().any(|e| e.text.as_deref() == Some("1800×900")), "the label says the picture's own size");
    rt.click("image-chip-1-face");
    until(&mut rt, "the viewer's copy", |images| images.picture(&sharp).is_some());
    assert_eq!(rt.state.images.picture(&sharp).map(|p| p.pixels.size()), Some((1800, 900)));
    rt.update(|s, _| image_store::close(s));
    // Other pictures push both copies out of the budget: the tile keeps its place, and drawing it asks again.
    for index in 0..3 { rt.state.images.admit(&format!("big{index}"), Picture { bytes: image_store::MAX_BYTES / 3, ..Picture::rgba(1, 1, vec![0, 0, 0, 255]) }); }
    assert!(rt.state.images.picture(&tile).is_none(), "let go");
    rt.frame(1.0 / 60.0);
    assert_eq!(rt.find_all_by_role("button", "View image #1").len(), 1, "the tile stays");
    until(&mut rt, "the picture again", |images| images.picture(&tile).is_some());
    for _ in 0..5 { rt.frame(1.0 / 60.0); rt.update(|s, _tx| { crate::image_store::tick(s); }); }
    assert!(!rt.state.images.any_loading(), "one asking settles it");
}
