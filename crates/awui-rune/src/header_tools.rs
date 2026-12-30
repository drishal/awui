//! Web `HeaderTools.tsx`: the chat header's icon row in the person's stored order (`header-order.ts`).
//! The shared `awui-view::header_order` model owns the order and the drag geometry (slot, clamp, shift);
//! this module owns the native row: which tools show in this chat, the pointer drag with its latest
//! travel, the step-aside offset, the lifted face, Alt+Shift+Arrow and per-device persistence.
//!
//! Each icon is one focusable button keyed `head-tool-<name>` (as `HeaderTools.tsx` wraps its button in
//! `.head-tool`). Its layout place in the row moves when the order changes; `.offset` carries the drag's
//! sideways move and the step-aside of the icons it passes. A dragged icon must record the latest
//! pointer travel on every Move; holding the Down value leaves the lift at 0 and drops nothing.

use std::sync::Arc;

use awui_view::header_order::{self, HeaderTool, ToolRect};
use rune::{Anim, Color, Drag, El, KeyEvent, Phase, TextStyle, el, row, text};

use crate::{State, icons, theme, ui};

/// How far the pointer travels before the icon lifts (the web's 5 px).
const LIFT_PX: f32 = 5.0;
/// The row's icon gap (`header.css`'s `.head-group` gap: 4px).
const TOOL_GAP: f32 = 4.0;
/// Icon button side (the web `.chat-header .icon-btn`: 32 px, glyph 16).
const TOOL_SIZE: f32 = 32.0;
/// The web's `SPLIT_QUERY`: the chat-beside tool appears from this window width.
const SPLIT_MIN_W: f32 = 1180.0;

/// A pointer gesture on the icon at `from`, in the shown order when it began.
#[derive(Clone)]
pub(crate) struct HeaderDrag {
    /// The icons on screen when the drag began, in their order.
    pub shown: Vec<HeaderTool>,
    /// The dragged icon's index in `shown`.
    pub from: usize,
    /// Clamped pointer travel since Down: where the lifted icon sits.
    pub dx: f32,
    /// Raw pointer travel since Down (latest Move). Drives the 5 px lift and is never frozen at Down.
    pub pointer_dx: f32,
    /// The slot the icon would drop into now.
    pub to: usize,
    /// Whether the pointer travelled past the lift threshold.
    pub active: bool,
    /// Each shown icon's box when the drag began.
    pub rects: Vec<ToolRect>,
}

fn name(tool: HeaderTool) -> &'static str {
    match tool {
        HeaderTool::Document => "document",
        HeaderTool::Terminal => "terminal",
        HeaderTool::Github => "github",
        HeaderTool::Context => "context",
        HeaderTool::Split => "split",
        HeaderTool::Commands => "commands",
        HeaderTool::Menu => "menu",
    }
}

/// Whether the chat-beside tool fits this window (`SPLIT_QUERY`, 1180 px).
fn split_fits() -> bool {
    rune::memo::layout_with("root", |rect| rect[2]).unwrap_or(1280.0) >= SPLIT_MIN_W
}

/// The tools this chat shows, in the stored order. The web hides an icon that does not apply: project
/// tools need a workspace, the context panel and chat-beside need a chat, chat-beside also needs a wide
/// window, and a narrow header folds its tools into the More menu (which keeps `menu`). A hidden icon
/// still keeps its slot in the stored order through `move_shown`.
fn shown_tools(s: &State) -> Vec<HeaderTool> {
    let narrow = ui::header_narrow();
    let session = s.session.is_some();
    let workspace = s.session.as_ref().is_some_and(|session| session.file_client().is_some());
    header_order::read_header_order(s.prefs.value("headerOrder"))
        .into_iter()
        .filter(|tool| match tool {
            HeaderTool::Document | HeaderTool::Terminal | HeaderTool::Github => workspace && !narrow,
            // The web keeps Active work in the header on a phone and folds only the project tools and
            // Commands, so the context button still opens the sheet on a narrow screen.
            // With Live Island there is no panel to show; its usage ring still stands in for the composer's.
            HeaderTool::Context => session && (!crate::context_ui::in_island(s) || usage_fallback(s)),
            // A window this wide is never a phone: a chat squeezed by its panes keeps the one tool that closes a pane.
            HeaderTool::Split => session && split_fits(),
            HeaderTool::Commands => !narrow,
            HeaderTool::Menu => true,
        })
        .collect()
}

/// The layout boxes of the shown icons, read while the view builds (layout reads outside a build are
/// not available to handlers). They are layout rects without the drag's offset, which is what the drag's
/// slot geometry measures.
fn tool_rects(s: &State, shown: &[HeaderTool]) -> Vec<ToolRect> {
    shown
        .iter()
        .map(|tool| {
            let key = if *tool == HeaderTool::Context && crate::context_ui::in_island(s) { "head-context-usage".to_string() } else { format!("head-tool-{}", name(*tool)) };
            rune::memo::layout_with(&key, |rect| ToolRect { left: rect[0] as f64, width: rect[2] as f64 })
                .unwrap_or(ToolRect { left: 0.0, width: TOOL_SIZE as f64 })
        })
        .collect()
}

/// The header owns usage only while the composer's ring cannot be used.
fn usage_fallback(s: &State) -> bool {
    crate::header_usage_visible(s) && crate::usage_label(s).is_some()
}

/// Write the moved order back into the whole order, keeping hidden icons in their slots. The default
/// order is not stored (a fresh device reads its default), as the web saves `null` for it.
fn commit(s: &mut State, from: usize, to: usize, shown: &[HeaderTool]) {
    let order = header_order::read_header_order(s.prefs.value("headerOrder"));
    let Some(next) = header_order::move_shown(&order, shown, from as f64, to as f64) else { return };
    if header_order::same_order(&next, &header_order::HEADER_DEFAULT) {
        s.prefs.remove("headerOrder");
    } else {
        let value = serde_json::to_value(&next).expect("known header tool ids serialize");
        s.prefs.set_value("headerOrder", value);
    }
}

fn action(tool: HeaderTool) -> fn(&mut State) {
    match tool {
        HeaderTool::Document => |s| s.toggle_document(),
        HeaderTool::Terminal => |s| s.toggle_terminal(),
        HeaderTool::Github => |s| s.toggle_github(),
        HeaderTool::Context => |s| s.open_context(),
        HeaderTool::Split => crate::side_ui::toggle,
        HeaderTool::Commands => crate::palette_ui::open,
        HeaderTool::Menu => |s| s.pop(3),
    }
}


/// Desktop-only `is-on`: on a phone the button keeps `wide=false`, even with its sheet open.
pub(crate) fn context_active(s: &State) -> bool {
    !crate::ui::narrow() && s.ctx_open && s.ctx_selected
}

/// Whether this tool's pane is showing, as `aria-pressed` and `.is-on` say on the web.
fn is_on(s: &State, tool: HeaderTool) -> bool {
    matches!((tool, &s.file_open), (HeaderTool::Document, Some(crate::FileOpen::Document(_))) | (HeaderTool::Terminal, Some(crate::FileOpen::Terminal)) | (HeaderTool::Github, Some(crate::FileOpen::Github)))
        || matches!(tool, HeaderTool::Context if context_active(s))
        || matches!(tool, HeaderTool::Split if crate::side_ui::on_screen(s))
}

pub(crate) fn look(s: &State, tool: HeaderTool) -> (&'static str, icons::Glyph, Color) {
    let t = &s.theme;
    // `header.css` `.icon-btn.is-on`: primary ink on a neutral box, never a blue icon.
    let ink = if is_on(s, tool) { t.text } else { t.muted };
    match tool {
        HeaderTool::Document => ("Read a project document", icons::FILE, ink),
        HeaderTool::Terminal => ("Terminal", icons::TERMINAL, ink),
        HeaderTool::Github => ("GitHub and pull requests", icons::BRANCH, ink),
        HeaderTool::Context => {
            // `ContextButton`: the phone's Expand is always closed, even while its sheet is up.
            let narrow = crate::ui::narrow();
            let closed = !context_active(s);
            let label = if narrow { "Expand chat context" } else if closed { "Show chat context" } else { "Hide chat context" };
            (label, if s.requests.is_empty() { icons::SIDEBAR } else { icons::WARNING }, if is_on(s, tool) { t.text } else if s.requests.is_empty() { t.muted } else { t.warn })
        },
        HeaderTool::Split => (if crate::side_ui::on_screen(s) { "Close the chat beside" } else { "Open a chat beside" }, icons::SPLIT, ink),
        HeaderTool::Commands => ("Commands", icons::SEARCH, t.muted),
        HeaderTool::Menu => ("More", icons::MORE, if s.more_open { t.text } else { t.muted }),
    }
}

fn slot(s: &State, tool: HeaderTool, shown: &[HeaderTool], rects: &Arc<[ToolRect]>, index: usize, drag: Option<&HeaderDrag>) -> El {
    let t = &s.theme;
    let lifted = drag.is_some_and(|d| d.from == index);
    let offset = match drag {
        Some(d) if lifted => d.dx,
        Some(d) => header_order::tool_shift(&d.rects, index as f64, d.from as f64, d.to as f64) as f32,
        None => 0.0,
    };
    let (label, glyph, ink) = look(s, tool);
    let on = is_on(s, tool);
    let summary = if matches!(tool, HeaderTool::Context) { crate::context_summary(s) } else { awui_view::context_panel::ContextSummary { requests: 0, work: 0, status: 0, priority: None, count: 0, name: String::new(), description: String::new() } };
    let count = summary.count;
    let press = action(tool);
    let id = format!("head-tool-{}", name(tool));
    let mut slot = row()
        .key(id.clone())
        .role("button")
        .label(if summary.name.is_empty() { label.to_string() } else { format!("{label}, {}", summary.name) })
        .description(if summary.description.is_empty() { "Active work, agent runs and review context".to_string() } else { summary.description.clone() })
        .focusable(true)
        .expanded(matches!(tool, HeaderTool::Context) && context_active(s))
        .size(TOOL_SIZE, TOOL_SIZE)
        .radius(8.0)
        .center()
        .fill(if lifted { t.card() } else if on { t.header_tool_on() } else { Color::TRANSPARENT })
        .border(if on { 1.0 } else { 0.0 }, t.hairline_strong())
        .hover(if lifted { t.card() } else if on { t.header_tool_on() } else { t.hover() })
        .offset(offset, 0.0)
        // The lifted icon follows the pointer at once; the icons it passes step aside on the web's
        // 0.38 s spring curve, and every order change glides its slots on the same curve.
        .offset_motion(if lifted { Anim::INSTANT } else { theme::SPRING_CURVE.into() })
        .frame_motion(theme::SPRING_CURVE)
        .motion(theme::SPRING)
        .on_press(move |s: &mut State| press(s));
    if lifted {
        // The lifted face (`header.css` `.head-tool.is-lifted .icon-btn`): card, floating shadow, 1.06×,
        // painted above the row's neighbours.
        slot = slot.scale(1.06).shadow(6.0, 16.0, t.bg.alpha(0.55)).paint_order(2);
    }
    slot = slot.child(ui::icon("glyph", glyph, 16.0, ink));
    if count > 0 {
        // The web's `.head-badge`: accent on the top-right, outside the hit target (its span has
        // `pointer-events: none`). `pin(right: 1)` preserves that right edge for the `9+` cap.
        let word = if count > 9 { "9+".to_string() } else { count.to_string() };
        slot = slot.child(
            row()
                .key("head-badge")
                .pin(None, Some(2.0), Some(1.0), None)
                .min_w(14.0)
                .h(14.0)
                .px(3.0)
                .radius(7.0)
                .fill(t.accent)
                .center()
                .inert()
                .child(text(word).font(TextStyle::new(9.5, 600.0).lh(14.0)).color(t.accent_fg).font_features([(*b"tnum", 1)])),
        );
    }
    if shown.len() > 1 {
        let items: Arc<[HeaderTool]> = Arc::from(shown.to_vec());
        let start_rects = rects.clone();
        let key_items = items.clone();
        let from = index;
        let focus_id = id.clone();
        slot = slot.on_drag(move |s: &mut State, d: &mut Drag, tx: &mut rune::Tx| match d.phase {
            Phase::Down => {
                s.header_drag = Some(HeaderDrag { shown: items.to_vec(), from, dx: 0.0, pointer_dx: 0.0, to: from, active: false, rects: start_rects.to_vec() });
            }
            Phase::Move => {
                let Some(drag) = s.header_drag.as_mut().filter(|drag| drag.from == from && drag.shown.as_slice() == items.as_ref()) else { return };
                drag.pointer_dx = d.dx;
                let dx = header_order::clamp_tool_drag(&drag.rects, drag.from as f64, d.dx as f64);
                drag.dx = dx as f32;
                if drag.pointer_dx.abs() >= LIFT_PX {
                    drag.active = true;
                }
                drag.to = header_order::tool_slot(&drag.rects, drag.from as f64, dx) as usize;
                tx.animated();
            }
            Phase::Up => {
                let Some(drag) = s.header_drag.take() else { return };
                if !drag.active {
                    // A press that never lifted is the button's click; its own motion stays.
                    return;
                }
                if d.cancelled() || drag.from != from || drag.shown.as_slice() != items.as_ref() {
                    // A cancelled or stale lift returns its icons to rest at once.
                    tx.instant();
                    return;
                }
                commit(s, drag.from, drag.to, &drag.shown);
                tx.animated();
                return;
            }
        });
        slot = slot.on_key(move |s: &mut State, key: &KeyEvent, tx: &mut rune::Tx| {
            if key.key == rune::Key::Escape && s.header_drag.is_some() {
                s.header_drag = None;
                tx.instant();
                tx.cancel_pointer();
                return true;
            }
            if !key.mods.alt || !key.mods.shift || key.mods.ctrl || key.mods.cmd {
                return false;
            }
            let step = match key.key {
                rune::Key::Left => -1i32,
                rune::Key::Right => 1,
                _ => return false,
            };
            let to = from as i32 + step;
            if to < 0 || to >= key_items.len() as i32 {
                return false;
            }
            commit(s, from, to as usize, &key_items);
            tx.focus(focus_id.clone(), true);
            tx.instant();
            true
        });
    }
    slot
}

/// The chat header's icon row (`HeaderTools.tsx`): each shown icon in its slot, the row's 4 px gap,
/// and the drag's offsets. The tree order stays the stored order while dragging; the lifted icon
/// paints above via its paint order rather than moving in the tree.
pub(crate) fn tools(s: &State) -> El {
    let items = shown_tools(s);
    let drag = s.header_drag.as_ref().filter(|drag| drag.active && drag.shown == items);
    let rects: Arc<[ToolRect]> = Arc::from(if items.len() > 1 { tool_rects(s, &items) } else { Vec::new() });
    let mut icons_row = row().key("head-tools").gap(TOOL_GAP).items_center();
    for (index, tool) in items.iter().copied().enumerate() {
        // Nothing changes for a tool without a Context fallback: keep the original slot in the original row.
        if tool != HeaderTool::Context || !usage_fallback(s) {
            icons_row = icons_row.child(slot(s, tool, &items, &rects, index, drag));
            continue;
        }
        let usage_label = crate::usage_label(s).expect("the checked report supplied a label");
        let usage = el().key("head-context-usage")
            .role("button").label(usage_label).description("Open context and model usage")
            .focus_return("head-context-usage")
            .focusable(true).size(TOOL_SIZE, TOOL_SIZE).radius(8.0).center().hover(s.theme.hover())
            .on_press(crate::open_context_details_from_header)
            .children(crate::context_details::for_current(s).or_else(|| Some(crate::context_details::empty())).map(|report| crate::context_details::pie_at(&report, &s.theme, 16.0, s.context_sweep.shown(report.share().unwrap_or(0.0).clamp(0.0, 1.0)))));
        if crate::context_ui::in_island(s) {
            icons_row = icons_row.child(usage);
            continue;
        }
        let group = row().key("head-context-group").gap(6.0).items_center()
            .child(usage)
            .child(slot(s, tool, &items, &rects, index, drag));
        icons_row = icons_row.child(group);
    }
    icons_row
}
