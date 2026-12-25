//! How the terminal's rows are drawn: one Rune grid row per screen row, kept until that row, the theme, the cell size or the
//! selection over it changes, so a busy last line never shapes the rest of the screen again.
//!
//! Letters are one shaped line on the mono face's own pitch. Whatever that face may not hold at exactly one cell (wide
//! characters, emoji, icons, other scripts) sits on its own column, so a fallback font can't move the text after it. Lines
//! under and through text, and box drawing, are rectangles on whole device pixels: the web's painter.ts and box-glyphs.ts.

use std::rc::Rc;

use rune::{Color, GridRow, LineCap, Shape, Span, TextStyle};

use crate::term::screen::{Cell, Grid, Line, Rgb, Underline};
use crate::terminal_ui::{Pitch, CELL_W};
use crate::theme::Theme;

/// Everything but the row itself that its picture depends on.
#[derive(Clone, Copy, PartialEq)]
struct Look {
    pitch: Pitch,
    text: Color,
    surface: Color,
    selection: Color,
}

type Selected = Option<(u16, u16)>;

#[derive(Default)]
pub struct RowCache {
    look: Option<Look>,
    rows: Vec<(Rc<Line>, Selected, Rc<GridRow>)>,
}

impl RowCache {
    pub fn rows(&mut self, t: &Theme, pitch: Pitch, grid: &Grid, selection: Option<((u16, u16), (u16, u16))>) -> Vec<Rc<GridRow>> {
        let look = Look { pitch, text: t.text, surface: t.surface, selection: t.accent.alpha(0.28) };
        if self.look != Some(look) {
            self.look = Some(look);
            self.rows.clear();
        }
        let selection = selection.filter(|(a, b)| a != b).map(|(a, b)| if a <= b { (a, b) } else { (b, a) });
        let rows = (0u16..).zip(&grid.lines).map(|(r, line)| {
            let selected = selection.filter(|((r0, _), (r1, _))| (*r0..=*r1).contains(&r)).map(|((r0, c0), (r1, c1))| (if r == r0 { c0 } else { 0 }, if r == r1 { c1 + 1 } else { grid.cols }));
            let same = |(old, over, _): &&(Rc<Line>, Selected, Rc<GridRow>)| Rc::ptr_eq(old, line) && *over == selected;
            let kept = self.rows.get(usize::from(r)).filter(same).or_else(|| self.rows.iter().find(same));
            let row = kept.map_or_else(|| Rc::new(grid_row(line, look, selected)), |(_, _, row)| row.clone());
            (line.clone(), selected, row)
        }).collect();
        self.rows = rows;
        self.rows.iter().map(|(_, _, row)| row.clone()).collect()
    }
}

fn rgb(c: Rgb) -> Color {
    crate::theme::hex_color(&format!("#{:02x}{:02x}{:02x}", c.r, c.g, c.b))
}

/// The ink and the wash behind one cell: its own colours, swapped when inverse, else the scheme's.
fn colours(look: &Look, cell: &Cell) -> (Color, Option<Color>) {
    let (fg, bg) = (cell.fg.map(rgb), cell.bg.map(rgb));
    let (ink, wash) = if cell.inverse { (bg.unwrap_or(look.surface), Some(fg.unwrap_or(look.text))) } else { (fg.unwrap_or(look.text), bg) };
    (if cell.faint { ink.alpha(0.6) } else { ink }, wash)
}

/// The mono face stepped by the cell: a cell is whole device pixels, the face's own step (7.5 points) often is not, and
/// one shaped line would leave its columns by the difference at every letter.
fn face(pitch: Pitch) -> TextStyle {
    TextStyle { tracking: pitch.w - CELL_W, ..TextStyle::new(12.5, 400.0).lh(pitch.h).mono() }
}

fn grid_row(line: &Line, look: Look, selected: Selected) -> GridRow {
    let pitch = look.pitch;
    let base = face(pitch);
    let cells = &line.cells;
    let (mut text, mut spans, mut own) = (String::new(), Vec::<Span>::new(), Vec::new());
    let mut shape = Shape::new();
    let mut fills: Vec<(u16, u16, Color)> = Vec::new();
    // Trailing blanks draw nothing: shaping stops at the last cell that holds something.
    let end = cells.iter().rposition(|cell| !cell.ch.trim().is_empty()).map_or(0, |at| at + 1);
    let mut from = 0;
    while from < cells.len() {
        // A run shares every style, and so one ink, one wash and one line under it.
        let head = &cells[from];
        let to = from + cells[from..].iter().take_while(|cell| same_style(head, cell)).count();
        let (ink, wash) = colours(&look, head);
        if let Some(wash) = wash {
            fills.push((from as u16, to as u16, wash));
        }
        shape = lines(shape, head, from as f32 * pitch.w, to as f32 * pitch.w, pitch, ink);
        let start = text.len();
        for (col, cell) in cells.iter().enumerate().take(to.min(end)).skip(from) {
            let mut chars = cell.ch.chars();
            let single = chars.next().filter(|_| chars.next().is_none());
            if cell.spacer || cell.invisible || cell.ch.trim().is_empty() {
                text.push(' ');
            } else if let Some(ch) = single.filter(|ch| !cell.wide && matches!(ch, '!'..='~' | '\u{a1}'..='\u{ac}' | '\u{ae}'..='\u{24f}')) {
                text.push(ch);
            } else {
                text.push(' ');
                if !single.is_some_and(|ch| box_art(&mut shape, ch, col as f32 * pitch.w, pitch, ink)) {
                    own.push((col as u16, 1 + u16::from(cell.wide), cell));
                }
            }
        }
        if text.len() > start {
            let mut span = Span::new(start, text.len()).color(ink);
            span.weight = head.bold.then_some(700.0);
            span.italic = head.italic;
            spans.push(span);
        }
        from = to;
    }
    let mut row = GridRow::new(text, spans, base).wraps(line.wraps);
    for (from, to, wash) in fills {
        row = row.fill(from, to, wash);
    }
    if let Some((from, to)) = selected {
        row = row.fill(from, to, look.selection);
    }
    for (col, width, cell) in own {
        let mut style = base;
        style.weight = if cell.bold { 700.0 } else { 400.0 };
        row = row.cell(col, width, cell.ch.clone(), if cell.italic { style.italic() } else { style }, colours(&look, cell).0);
    }
    row.shape(shape)
}

fn same_style(a: &Cell, b: &Cell) -> bool {
    let style = |c: &Cell| (c.fg, c.bg, c.bold, c.italic, c.faint, c.invisible, c.strike, c.overline, c.underline, c.underline_color, c.inverse);
    style(a) == style(b)
}

/// Underline, strike-through and overline across the cells `left..right`, in whole device pixels.
fn lines(mut shape: Shape, cell: &Cell, left: f32, right: f32, pitch: Pitch, ink: Color) -> Shape {
    let px = 1.0 / pitch.scale;
    let thick = pitch.scale.round().max(1.0) * px;
    let whole = |y: f32| (y * pitch.scale).round() * px;
    let bar = |shape: Shape, x: f32, y: f32, w: f32, color| shape.rect([x, y, w, thick], color);
    let at = whole(pitch.h - 2.0).min(pitch.h - thick);
    let color = cell.underline_color.map_or(ink, rgb);
    let marks = |mut shape: Shape, step: f32, long: f32| {
        // Counted, never summed: a long run would drift off the pixels.
        for i in 0..((right - left) / (step * thick)).ceil() as usize {
            let x = left + i as f32 * step * thick;
            shape = bar(shape, x, at, (long * thick).min(right - x), color);
        }
        shape
    };
    shape = match cell.underline {
        Underline::None => shape,
        Underline::Double => bar(bar(shape, left, at - 2.0 * thick, right - left, color), left, at, right - left, color),
        // One wave per cell, so a word's wave runs on through a change of colour.
        Underline::Curly => {
            let quarters = ((right - left) / pitch.w * 8.0).round() as usize;
            let wave = |i: usize| [left + i as f32 * pitch.w / 8.0, at - (i as f32 * std::f32::consts::FRAC_PI_4).sin()];
            shape.stroke_with((0..=quarters).map(wave).collect::<Vec<_>>(), false, thick, LineCap::Butt, color)
        }
        Underline::Dotted => marks(shape, 2.0, 1.0),
        Underline::Dashed => marks(shape, 4.0, 3.0),
        _ => bar(shape, left, at, right - left, color),
    };
    if cell.strike {
        shape = bar(shape, left, whole(pitch.h / 2.0), right - left, ink);
    }
    if cell.overline {
        shape = bar(shape, left, 0.0, right - left, ink);
    }
    shape
}

/// U+2500 to U+257F: the weight of the left, right, up and down arms, 0 none, 1 light, 2 heavy; 9999 is the font's
/// (dashes, diagonals and double lines). The web's table (`box-glyphs.ts`), checked equal by a test.
const ARMS: &str = "11002200001100229999999999999999\
99999999999999990101020101020202\
10012001100220020110021001200220\
10102010102020200111021101210112\
01220221021202221011201110211012\
10222021201220221101210112012201\
11022102120222021110211012102210\
11202120122022201111211112112211\
11211112112221211221211212122221\
22122122122222229999999999999999\
99999999999999999999999999999999\
99999999999999999999999999999999\
99999999999999999999999999999999\
99999999999999999999010110011010\
01109999999999991000001001000001\
20000020020000021200001221000021";

/// Box drawing and block characters as rectangles that run to the cell's edges, so a program's borders join between rows
/// whatever the font does. `false` leaves the character to the font.
fn box_art(shape: &mut Shape, ch: char, left: f32, pitch: Pitch, ink: Color) -> bool {
    let cp = ch as usize;
    if !(0x2500..=0x259f).contains(&cp) {
        return false;
    }
    let (w, h) = ((pitch.w * pitch.scale).round(), (pitch.h * pitch.scale).round());
    let light = pitch.scale.round().max(1.0);
    if (0x256d..=0x2570).contains(&cp) {
        // A rounded corner: a quarter arc between the middles of two edges, where the neighbours' lines end.
        let (right, down) = (matches!(cp, 0x256d | 0x2570), cp <= 0x256e);
        let middle = |size: f32| ((size - light) / 2.0).floor() + light / 2.0;
        let (cx, cy) = (if right { w } else { 0.0 }, if down { h } else { 0.0 });
        let points: Vec<[f32; 2]> = (0..=8).map(|i| {
            let (sin, cos) = (i as f32 * std::f32::consts::PI / 16.0).sin_cos();
            [left + (cx + (middle(w) - cx) * cos) / pitch.scale, (cy + (middle(h) - cy) * sin) / pitch.scale]
        }).collect();
        *shape = std::mem::take(shape).stroke_with(points, false, light / pitch.scale, LineCap::Butt, ink);
        return true;
    }
    let Some(rects) = (if cp < 0x2580 { arms(cp - 0x2500, w, h, light) } else { Some(blocks(cp, w, h)) }) else { return false };
    for ([x, y, w, h], alpha) in rects {
        *shape = std::mem::take(shape).rect([left + x / pitch.scale, y / pitch.scale, w / pitch.scale, h / pitch.scale], ink.alpha(ink.a * alpha));
    }
    true
}

type Rects = Vec<([f32; 4], f32)>;

fn arms(index: usize, w: f32, h: f32, light: f32) -> Option<Rects> {
    let weights = ARMS.as_bytes().get(index * 4..index * 4 + 4)?;
    if weights == b"9999" {
        return None;
    }
    let [l, r, u, d] = [0, 1, 2, 3].map(|i| f32::from(weights[i] - b'0') * light);
    // The crossing's box, where the upright and the level lines meet, centred on whole pixels.
    let (across, along) = (u.max(d), l.max(r));
    let (cx, cy) = (((w - across) / 2.0).floor(), ((h - along) / 2.0).floor());
    // How far an arm reaches in from its edge: over the crossing, or to the middle (all the way when both halves match).
    let reach = |near: bool, size: f32, corner: f32, band: f32, twin: bool| match (band > 0.0, near) {
        (true, true) => (0.0, corner + band),
        (true, false) => (corner, size),
        (false, true) => (0.0, if twin { size } else { (size / 2.0).floor() }),
        (false, false) => (if twin { size } else { (size / 2.0).floor() }, size),
    };
    let mut out = Rects::new();
    for (weight, near) in [(l, true), (r, false)] {
        let (from, to) = reach(near, w, cx, across, l == r);
        if weight > 0.0 && to > from {
            out.push(([from, cy + ((along - weight) / 2.0).floor(), to - from, weight], 1.0));
        }
    }
    for (weight, near) in [(u, true), (d, false)] {
        let (from, to) = reach(near, h, cy, along, u == d);
        if weight > 0.0 && to > from {
            out.push(([cx + ((across - weight) / 2.0).floor(), from, weight, to - from], 1.0));
        }
    }
    Some(out)
}

fn blocks(cp: usize, w: f32, h: f32) -> Rects {
    let eighths = |size: f32, n: usize| (size * n as f32 / 8.0).round();
    let (half_w, half_h) = (eighths(w, 4), eighths(h, 4));
    let one = |rect| vec![(rect, 1.0)];
    match cp {
        0x2580 => one([0.0, 0.0, w, half_h]),
        0x2581..=0x2588 => {
            let bar = eighths(h, cp - 0x2580);
            one([0.0, h - bar, w, bar])
        }
        0x2589..=0x258f => one([0.0, 0.0, eighths(w, 0x2590 - cp), h]),
        0x2590 => one([w - half_w, 0.0, half_w, h]),
        0x2591..=0x2593 => vec![([0.0, 0.0, w, h], (cp - 0x2590) as f32 / 4.0)],
        0x2594 => one([0.0, 0.0, w, eighths(h, 1)]),
        0x2595 => one([w - eighths(w, 1), 0.0, eighths(w, 1), h]),
        // The quadrants, a bit each: upper left, upper right, lower left, lower right.
        _ => {
            let filled = [0b0010, 0b0001, 0b1000, 0b1011, 0b1001, 0b1110, 0b1101, 0b0100, 0b0110, 0b0111][cp - 0x2596];
            let corners = [[0.0, 0.0, half_w, half_h], [half_w, 0.0, w - half_w, half_h], [0.0, half_h, half_w, h - half_h], [half_w, half_h, w - half_w, h - half_h]];
            corners.into_iter().enumerate().filter(|(i, _)| filled & (0b1000 >> i) != 0).map(|(_, rect)| (rect, 1.0)).collect()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::term::screen::Screen;

    #[test]
    fn letters_step_by_the_cell_at_every_scale() {
        fn view(pitch: &Pitch, _: &mut rune::Cx<Pitch>) -> rune::El {
            rune::row().child(rune::text("m".repeat(80)).key("line").font(face(*pitch)))
        }
        for scale in [1.0, 1.25, 1.5, 1.75, 2.0] {
            let pitch = Pitch::at(scale);
            let mut rt = rune::Runtime::new(pitch, view, (1280.0, 100.0), rune::Env::new(true, scale));
            for face in crate::FONTS { rt.add_static_font(face); }
            rt.set_font_families(crate::ui::FONT_STACKS_BUNDLED.0, crate::ui::FONT_STACKS_BUNDLED.1);
            rt.frame(0.0);
            let width = rt.elements().into_iter().find(|e| e.key.as_deref() == Some("line")).unwrap().rect[2];
            assert!((width - 80.0 * pitch.w).abs() < 1.0, "80 letters at {scale}: {width}, their cells {}", 80.0 * pitch.w);
        }
    }

    #[test]
    fn a_row_is_drawn_again_only_when_something_about_it_changed() {
        let (dark, light) = (Theme::dark(), Theme::light());
        let pitch = Pitch::at(1.0);
        let mut screen = Screen::new(20, 4).unwrap();
        screen.feed("one\r\ntwo\r\nthree\r\n");
        let mut cache = RowCache::default();
        let mut draw = |screen: &mut Screen, t: &Theme, selection| cache.rows(t, pitch, &screen.snapshot(), selection);
        let changed = |a: &[Rc<GridRow>], b: &[Rc<GridRow>]| (0..4).filter(|&r| !Rc::ptr_eq(&a[r], &b[r])).collect::<Vec<_>>();
        let first = draw(&mut screen, &dark, None);
        screen.feed("$ ls");
        let typed = draw(&mut screen, &dark, None);
        assert_eq!(changed(&first, &typed), [3]);
        let selected = draw(&mut screen, &dark, Some(((2, 3), (1, 0))));
        assert_eq!(changed(&typed, &selected), [1, 2]);
        let cleared = draw(&mut screen, &dark, None);
        screen.feed("\r\n");
        let scrolled = draw(&mut screen, &dark, None);
        assert!((0..3).all(|r| Rc::ptr_eq(&cleared[r + 1], &scrolled[r])), "scrolled rows keep their picture");
        assert_eq!(changed(&scrolled, &draw(&mut screen, &light, None)), [0, 1, 2, 3]);
    }

    #[test]
    fn box_drawing_matches_the_webs_table_and_reaches_the_cells_edges() {
        let web = include_str!("../../../src/web/terminal/box-glyphs.ts");
        let table = web.split("const LINES =").nth(1).unwrap().split(';').next().unwrap();
        assert_eq!(table.chars().filter(char::is_ascii_digit).collect::<String>(), ARMS);
        let cross = arms(0x3c, 9.0, 21.0, 1.0).unwrap();
        assert!(cross.iter().any(|(r, _)| r[0] == 0.0) && cross.iter().any(|(r, _)| r[0] + r[2] == 9.0));
        assert!(cross.iter().any(|(r, _)| r[1] == 0.0) && cross.iter().any(|(r, _)| r[1] + r[3] == 21.0));
        assert_eq!(arms(0, 9.0, 21.0, 1.0).unwrap(), [([0.0, 10.0, 9.0, 1.0], 1.0)]);
        assert_eq!(arms(0x50, 9.0, 21.0, 1.0), None, "double lines are the font's");
        assert_eq!(blocks(0x2588, 9.0, 21.0), [([0.0, 0.0, 9.0, 21.0], 1.0)]);
        assert_eq!(blocks(0x259a, 8.0, 20.0), [([0.0, 0.0, 4.0, 10.0], 1.0), ([4.0, 10.0, 4.0, 10.0], 1.0)]);
    }
}
