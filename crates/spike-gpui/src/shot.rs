// --shot capture: read our own window back from the X server and save PNG.
// X11 only (this headless box runs Xvfb). On Wayland there is no window-level
// capture API in the kit, so --shot reports that instead of faking pixels.
use x11rb::connection::Connection;
use x11rb::protocol::xproto::*;
use x11rb::rust_connection::RustConnection;

pub fn capture_window_png(title_part: &str, out: &str) -> Result<(u32, u32), String> {
    let (conn, screen) = RustConnection::connect(None).map_err(|e| format!("x11 connect: {e}"))?;
    let root = conn.setup().roots[screen].root;
    let net_name = intern(&conn, b"_NET_WM_NAME")?;
    let utf8 = intern(&conn, b"UTF8_STRING")?;
    let needle = title_part.to_lowercase();
    let target = find_by_name(&conn, root, &needle, net_name, utf8, 0).ok_or_else(|| {
        format!("no X window with {title_part:?} in its title; on Wayland use grim instead")
    })?;
    let geom = conn
        .get_geometry(target)
        .map_err(|e| format!("geometry: {e}"))?
        .reply()
        .map_err(|e| format!("geometry reply: {e}"))?;
    let (w, h) = (geom.width as u32, geom.height as u32);
    if w == 0 || h == 0 {
        return Err("window has zero size".into());
    }
    let img = conn
        .get_image(
            ImageFormat::Z_PIXMAP,
            target,
            0,
            0,
            w as u16,
            h as u16,
            u32::MAX,
        )
        .map_err(|e| format!("get_image: {e}"))?
        .reply()
        .map_err(|e| format!("get_image reply: {e}"))?;
    // X pixmaps are BGRX/BGRA 32-bit; fold to RGB.
    let mut rgb = Vec::with_capacity((w * h * 3) as usize);
    for px in img.data.chunks_exact(4) {
        rgb.push(px[2]);
        rgb.push(px[1]);
        rgb.push(px[0]);
    }
    let file = std::fs::File::create(out).map_err(|e| format!("create {out}: {e}"))?;
    let mut enc = png::Encoder::new(std::io::BufWriter::new(file), w, h);
    enc.set_color(png::ColorType::Rgb);
    enc.set_depth(png::BitDepth::Eight);
    let mut wtr = enc.write_header().map_err(|e| format!("png header: {e}"))?;
    wtr.write_image_data(&rgb)
        .map_err(|e| format!("png data: {e}"))?;
    Ok((w, h))
}

fn intern(conn: &RustConnection, name: &[u8]) -> Result<Atom, String> {
    conn.intern_atom(false, name)
        .map_err(|e| format!("intern atom: {e}"))?
        .reply()
        .map(|r| r.atom)
        .map_err(|e| format!("intern reply: {e}"))
}

fn prop_text(conn: &RustConnection, win: Window, name: impl Into<Atom>, kind: impl Into<Atom>) -> String {
    get_property(conn, false, win, name, kind, 0, 256)
        .ok()
        .and_then(|c| c.reply().ok())
        .and_then(|r| String::from_utf8(r.value).ok())
        .unwrap_or_default()
}

fn find_by_name(
    conn: &RustConnection,
    win: Window,
    needle: &str,
    net_name: Atom,
    utf8: Atom,
    depth: u32,
) -> Option<Window> {
    if depth > 8 {
        return None;
    }
    let legacy = prop_text(conn, win, AtomEnum::WM_NAME, AtomEnum::STRING);
    let net = prop_text(conn, win, net_name, utf8);
    if legacy.to_lowercase().contains(needle) || net.to_lowercase().contains(needle) {
        return Some(win);
    }
    let tree = conn.query_tree(win).ok()?.reply().ok()?;
    for child in tree.children {
        if let Some(hit) = find_by_name(conn, child, needle, net_name, utf8, depth + 1) {
            return Some(hit);
        }
    }
    None
}
