// awui dark theme colours, copied from src/web/styles/tokens.css (dark branch).
// One idea per line: each const names one awui token.
use gpui_kit::Rgba;

const fn hex(v: u32) -> Rgba {
    Rgba {
        r: ((v >> 16) & 0xff) as f32 / 255.0,
        g: ((v >> 8) & 0xff) as f32 / 255.0,
        b: (v & 0xff) as f32 / 255.0,
        a: 1.0,
    }
}

pub const BG: Rgba = hex(0x0e1014);
pub const SURFACE: Rgba = hex(0x171a20);
pub const SURFACE_2: Rgba = hex(0x22262e);
pub const SELECTION: Rgba = hex(0x34415b);
pub const BORDER: Rgba = hex(0x313137);
pub const TEXT: Rgba = hex(0xf5f6f7);
pub const TEXT_2: Rgba = hex(0xcfd3d6);
pub const MUTED: Rgba = hex(0x979da6);
pub const ACCENT: Rgba = hex(0x7aaaff);
pub const DANGER: Rgba = hex(0xf87171);
pub const WARN: Rgba = hex(0xf7ad31);
pub const OK: Rgba = hex(0x4ed17e);
pub const INFO: Rgba = hex(0x5ccfe6);
pub const THINKING: Rgba = hex(0xb69cff);
