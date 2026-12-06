// Right-column cards part 1: tool card, liquid progress, context ring,
// effort slider. Paint through GPUI canvas + PathBuilder; motion from the
// pasted awui curves (motion.rs) and the ported sim (effort.rs).
use std::cell::RefCell;
use std::rc::Rc;

use gpui_kit::{
    App, BorderStyle, Bounds, Context, Corners, Edges, FocusHandle, Hsla, InteractiveElement,
    IntoElement, MouseButton, ParentElement, PathBuilder, Pixels, Role, Stateful,
    StatefulInteractiveElement, Styled, WeakEntity, Window, canvas, div, point, px,
};
use gpui_kit::component::collapsible::Collapsible;

use crate::app::Demo;
use crate::effort::{self, EffortGeometry, LiquidState, Seg};
use crate::motion;
use crate::theme;

pub const EFFORT_STOPS: [f32; 5] = [0.08, 0.29, 0.5, 0.71, 0.92];

pub struct Cards {
    pub card_open: bool,
    open_anim: f32,
    pub progress: f32,
    pub effort: LiquidState,
    pub effort_level: usize,
    pub effort_drag: bool,
    pub effort_bounds: Rc<RefCell<Option<Bounds<Pixels>>>>,
    pub bar_bounds: Rc<RefCell<Option<Bounds<Pixels>>>>,
    focus_card: FocusHandle,
    focus_liquid: FocusHandle,
    focus_effort: FocusHandle,
}

impl Cards {
    pub fn new(cx: &mut Context<Demo>) -> Self {
        let stops = stop_xs(300.0);
        Cards {
            card_open: true,
            open_anim: 1.0,
            progress: 0.0,
            effort: LiquidState::new(stops[2], 5),
            effort_level: 2,
            effort_drag: false,
            effort_bounds: Rc::new(RefCell::new(None)),
            bar_bounds: Rc::new(RefCell::new(None)),
            focus_card: cx.focus_handle(),
            focus_liquid: cx.focus_handle(),
            focus_effort: cx.focus_handle(),
        }
    }
    fn stop_list(w: f32) -> Vec<f32> {
        stop_xs(w)
    }

    /// Advance loops and sims. Reduced motion freezes loops and snaps sims; `idle` (`--no-stream`)
    /// keeps the periodic loops still, so an idle measurement measures an idle screen. Returns true
    /// when a frame would differ from the last one.
    pub fn tick(&mut self, dt: f32, reduced: bool, idle: bool) -> bool {
        let before = (self.open_anim, self.progress, self.effort.thumb.x, self.effort.thumb.v, self.effort.tail.x);
        let target = if self.card_open { 1.0 } else { 0.0 };
        if reduced {
            self.open_anim = target;
            if (self.effort.thumb.x - self.effort.target).abs() > 0.001 {
                effort::snap_rest(&mut self.effort);
                self.effort.thumb.x = self.effort.target;
                self.effort.tail.x = self.effort.target;
            }
        } else {
            self.open_anim += (target - self.open_anim).clamp(-dt / 0.38, dt / 0.38);
            self.open_anim = self.open_anim.clamp(0.0, 1.0);
            if !idle {
                self.progress += dt / 4.0;
                if self.progress >= 1.0 {
                    self.progress -= 1.0;
                }
            }
            let w = self
                .effort_bounds
                .borrow()
                .map(|b| b.size.width.as_f32())
                .unwrap_or(300.0);
            let w = if w <= 0.0 { 300.0 } else { w };
            let stops = Self::stop_list(w);
            let steps = ((dt / effort::DT).round() as usize).clamp(1, 4);
            if !idle {
                for _ in 0..steps {
                    effort::simulate(&mut self.effort, &stops, effort::DT);
                }
                if effort::rested(&self.effort) {
                    effort::snap_rest(&mut self.effort);
                }
            }
        }
        before != (self.open_anim, self.progress, self.effort.thumb.x, self.effort.thumb.v, self.effort.tail.x)
    }

    pub fn open_eased(&self) -> f32 {
        motion::awui_spring(self.open_anim.clamp(0.0, 1.0))
    }

    pub fn toggle_card(&mut self) {
        self.card_open = !self.card_open;
    }

    pub fn step_progress(&mut self, frac: f32) {
        self.progress = ((frac * 10.0).round() / 10.0).clamp(0.0, 1.0);
    }

    pub fn effort_target(&mut self, level: usize, from: Option<usize>, reduced: bool) {
        let w = self
            .effort_bounds
            .borrow()
            .map(|b| b.size.width.as_f32())
            .unwrap_or(300.0);
        let w = if w <= 0.0 { 300.0 } else { w };
        let stops = Self::stop_list(w);
        self.effort_level = level.min(4);
        self.effort.target = stops[self.effort_level];
        if let Some(f) = from {
            self.effort.from = f;
            self.effort.armed = true;
        }
        if reduced {
            effort::snap_rest(&mut self.effort);
            self.effort.thumb.x = self.effort.target;
            self.effort.tail.x = self.effort.target;
        }
    }

    // -- tool card ------------------------------------------------------

    fn chevron(open_e: f32) -> gpui_kit::AnyElement {
        // A 12x12 chevron rotating from › (closed) to ⌄ (open) on the spring.
        let angle = (1.0 - open_e) * -90.0_f32.to_radians();
        let (cx, cy) = (6.0, 6.0);
        let rot = |x: f32, y: f32| {
            let (dx, dy) = (x - cx, y - cy);
            (
                cx + dx * angle.cos() - dy * angle.sin(),
                cy + dx * angle.sin() + dy * angle.cos(),
            )
        };
        let (ax, ay) = rot(4.0, 2.5);
        let (bx, by) = rot(8.0, 6.0);
        let (cx2, cy2) = rot(4.0, 9.5);
        let owned = vec![Seg::M(ax, ay), Seg::L(bx, by), Seg::L(cx2, cy2)];
        canvas(
            move |bounds: Bounds<Pixels>, _window: &mut Window, _cx: &mut App| bounds,
            move |bounds: Bounds<Pixels>,
                  _state: Bounds<Pixels>,
                  window: &mut Window,
                  _cx: &mut App| {
                let mut b = PathBuilder::stroke(px(2.0));
                let ox = bounds.origin.x;
                let oy = bounds.origin.y;
                for s in &owned {
                    match *s {
                        Seg::M(x, y) => b.move_to(point(ox + px(x), oy + px(y))),
                        Seg::L(x, y) => b.line_to(point(ox + px(x), oy + px(y))),
                        _ => {}
                    }
                }
                if let Ok(path) = b.build() {
                    window.paint_path(path, Hsla::from(theme::TEXT_2));
                }
            },
        )
        .w(px(12.))
        .h(px(12.))
        .into_any_element()
    }

    fn tool_card(&self, weak: WeakEntity<Demo>) -> Stateful<gpui_kit::Div> {
        let open_e = self.open_eased();
        let w1 = weak.clone();
        let w2 = weak.clone();
        let header = div()
            .id("toolcard-header")
            .track_focus(&self.focus_card)
            .tab_index(0)
            .role(Role::Button)
            .aria_label("tool card read plus tests, expanded. Activate to collapse.")
            .focus(|s| s.border_color(theme::ACCENT))
            .border_1()
            .border_color(theme::BG)
            .rounded(px(6.))
            .flex()
            .flex_row()
            .items_center()
            .gap(px(8.))
            .px(px(10.))
            .py(px(8.))
            .on_mouse_down(MouseButton::Left, move |_, _, cx| {
                w1.update(cx, |d: &mut Demo, _| d.cards.toggle_card())
                    .ok();
            })
            .on_key_down(move |event, _, cx| {
                if event.keystroke.key == " " || event.keystroke.key == "enter" {
                    w2.update(cx, |d: &mut Demo, _| d.cards.toggle_card())
                        .ok();
                }
            })
            .child(Self::chevron(open_e))
            .child(
                div()
                    .flex_1()
                    .font_family("Inter")
                    .text_size(px(12.))
                    .text_color(theme::TEXT)
                    .child("read + tests".to_string()),
            )
            .child(
                div()
                    .font_family("JetBrains Mono")
                    .text_size(px(10.))
                    .text_color(theme::OK)
                    .child("ok".to_string()),
            );
        let body = div()
            .flex()
            .flex_col()
            .px(px(10.))
            .pb(px(8.))
            .gap(px(6.))
            .opacity(open_e)
            .child(tool_row("read", "src/web/turns.ts", "2.1 KB"))
            .child(tool_row("command", "vitest run turns", "exit 0"))
            .child(
                div()
                    .font_family("JetBrains Mono")
                    .text_size(px(11.))
                    .rounded(px(4.))
                    .bg(theme::SELECTION)
                    .p(px(6.))
                    .text_color(theme::TEXT_2)
                    .child("+ 12 added   − 3 removed".to_string()),
            );
        div()
            .id("toolcard-frame")
            .flex()
            .flex_col()
            .rounded(px(8.))
            .bg(theme::SURFACE)
            .border_1()
            .border_color(theme::BORDER)
            .child(
                Collapsible::new()
                    .open(self.card_open)
                    .motion_id("toolcard")
                    .child(header)
                    .content(body),
            )
    }

    // -- liquid progress bar --------------------------------------------

    fn liquid_bar(&self, weak: WeakEntity<Demo>) -> Stateful<gpui_kit::Div> {
        let cell = self.bar_bounds.clone();
        let w1 = weak.clone();
        let p = self.progress;
        let bar = canvas(
            {
                let cell = cell.clone();
                move |bounds: Bounds<Pixels>, _window: &mut Window, _cx: &mut App| {
                    *cell.borrow_mut() = Some(bounds);
                    bounds
                }
            },
            move |bounds: Bounds<Pixels>,
                  _state: Bounds<Pixels>,
                  window: &mut Window,
                  _cx: &mut App| {
                paint_liquid_bar(bounds, p, window);
            },
        )
        .w_full()
        .h(px(18.));
        div()
            .id("liquid")
            .track_focus(&self.focus_liquid)
            .tab_index(0)
            .role(Role::Slider)
            .aria_label("test suite progress. Arrow keys adjust.")
            .focus(|s| s.border_color(theme::ACCENT))
            .border_1()
            .border_color(theme::BG)
            .rounded(px(6.))
            .flex()
            .flex_col()
            .gap(px(4.))
            .on_mouse_down(MouseButton::Left, move |event, _, cx| {
                let frac = click_frac(&cell, event.position.x);
                w1.update(cx, |d: &mut Demo, _| d.cards.step_progress(frac))
                    .ok();
            })
            .on_key_down({
                let w = weak.clone();
                move |event, _, cx| {
                    let delta = match event.keystroke.key.as_str() {
                        "left" => Some(-0.1),
                        "right" => Some(0.1),
                        _ => None,
                    };
                    if let Some(d) = delta {
                        w.update(cx, |dd: &mut Demo, _| {
                            let p = (dd.cards.progress + d).clamp(0.0, 1.0);
                            dd.cards.step_progress(p);
                        })
                        .ok();
                    }
                }
            })
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .child(
                        div()
                            .flex_1()
                            .font_family("Inter")
                            .text_size(px(11.))
                            .text_color(theme::MUTED)
                            .child("suite".to_string()),
                    )
                    .child(
                        div()
                            .font_family("JetBrains Mono")
                            .text_size(px(11.))
                            .text_color(theme::TEXT_2)
                            .child(format!("{}%", (p * 100.0).round() as u32)),
                    ),
            )
            .child(bar)
    }

    // -- context ring ----------------------------------------------------

    fn context_ring(&self) -> Stateful<gpui_kit::Div> {
        div()
            .id("context-ring")
            .flex()
            .flex_row()
            .items_center()
            .gap(px(10.))
            .child(
                canvas(
                    |bounds: Bounds<Pixels>, _window: &mut Window, _cx: &mut App| bounds,
                    |bounds: Bounds<Pixels>,
                     _state: Bounds<Pixels>,
                     window: &mut Window,
                     _cx: &mut App| {
                        paint_ring(bounds, 0.61, window);
                    },
                )
                .w(px(56.))
                .h(px(56.)),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .font_family("Inter")
                            .text_size(px(12.))
                            .text_color(theme::TEXT)
                            .child("context 61%".to_string()),
                    )
                    .child(
                        div()
                            .font_family("Inter")
                            .text_size(px(11.))
                            .text_color(theme::MUTED)
                            .child("fluid".to_string()),
                    ),
            )
    }

    // -- effort slider ---------------------------------------------------

    fn effort_slider(&self, weak: WeakEntity<Demo>) -> Stateful<gpui_kit::Div> {
        let w = self
            .effort_bounds
            .borrow()
            .map(|b| b.size.width.as_f32())
            .unwrap_or(300.0);
        let w = if w <= 0.0 { 300.0 } else { w };
        let stops = Self::stop_list(w);
        let geo = effort::geometry_of(&self.effort, &stops, w, 15.0);
        let stops_paint = stops.clone();
        let stops_down = stops.clone();
        let stops_move = stops.clone();
        let cell = self.effort_bounds.clone();
        let face = canvas(
            {
                let cell = cell.clone();
                move |bounds: Bounds<Pixels>, _window: &mut Window, _cx: &mut App| {
                    *cell.borrow_mut() = Some(bounds);
                    bounds
                }
            },
            move |bounds: Bounds<Pixels>,
                  _state: Bounds<Pixels>,
                  window: &mut Window,
                  _cx: &mut App| {
                paint_effort(bounds, &geo, &stops_paint, window);
            },
        )
        .w_full()
        .h(px(48.));
        let w1 = weak.clone();
        let w2 = weak.clone();
        let w3 = weak.clone();
        let c1 = cell.clone();
        let c2 = cell.clone();
        let face = div()
            .w_full()
            .child(face)
            .on_mouse_down(MouseButton::Left, move |event, _, cx| {
                let level = nearest_stop(&c1, &stops_down, event.position.x);
                w1.update(cx, |d: &mut Demo, _| {
                    d.cards.effort_drag = true;
                    let from = Some(d.cards.effort_level);
                    let reduced = d.reduced_motion;
                    d.cards.effort_target(level, from, reduced);
                })
                .ok();
            })
            .on_mouse_move(move |event, _, cx| {
                let dragging = w2
                    .update(cx, |d: &mut Demo, _| d.cards.effort_drag)
                    .unwrap_or(false);
                if dragging {
                    let level = nearest_stop(&c2, &stops_move, event.position.x);
                    w2.update(cx, |d: &mut Demo, _| {
                        let reduced = d.reduced_motion;
                        d.cards.effort_target(level, None, reduced);
                    })
                    .ok();
                }
            })
            .on_mouse_up(MouseButton::Left, move |_, _, cx| {
                w3.update(cx, |d: &mut Demo, _| {
                    d.cards.effort_drag = false;
                })
                .ok();
            });
        div()
            .id("effort")
            .track_focus(&self.focus_effort)
            .tab_index(0)
            .role(Role::Slider)
            .aria_label("effort. Left and right arrows move one stop.")
            .focus(|s| s.border_color(theme::ACCENT))
            .border_1()
            .border_color(theme::BG)
            .rounded(px(6.))
            .flex()
            .flex_col()
            .gap(px(2.))
            .on_key_down({
                let w = weak.clone();
                move |event, _, cx| {
                    let step: Option<i32> = match event.keystroke.key.as_str() {
                        "left" => Some(-1),
                        "right" => Some(1),
                        _ => None,
                    };
                    if let Some(s) = step {
                        w.update(cx, |dd: &mut Demo, _| {
                            let cur = dd.cards.effort_level as i32;
                            let next = (cur + s).clamp(0, 4) as usize;
                            let from = Some(dd.cards.effort_level);
                            let reduced = dd.reduced_motion;
                            dd.cards.effort_target(next, from, reduced);
                        })
                        .ok();
                    }
                }
            })
            .child(
                div()
                    .font_family("Inter")
                    .text_size(px(11.))
                    .text_color(theme::MUTED)
                    .child(format!("effort · {}", self.effort_level + 1)),
            )
            .child(face)
    }

    /// The right column (part 1). Approvals + flight + popup join in fx.rs.
    pub fn render(&self, weak: WeakEntity<Demo>) -> Stateful<gpui_kit::Div> {
        div()
            .id("cards")
            .flex()
            .flex_col()
            .gap(px(10.))
            .w(px(340.))
            .p(px(8.))
            .bg(theme::BG)
            .border_l_1()
            .border_color(theme::BORDER)
            .child(self.tool_card(weak.clone()))
            .child(self.liquid_bar(weak.clone()))
            .child(self.context_ring())
            .child(self.effort_slider(weak))
    }
}

pub fn stop_xs(w: f32) -> Vec<f32> {
    let pad = 14.0;
    EFFORT_STOPS
        .iter()
        .map(|f| pad + f * (w - 2.0 * pad))
        .collect()
}

fn click_frac(cell: &Rc<RefCell<Option<Bounds<Pixels>>>>, x: Pixels) -> f32 {
    if let Some(b) = *cell.borrow() {
        ((x - b.origin.x) / b.size.width).clamp(0.0, 1.0)
    } else {
        0.0
    }
}

fn nearest_stop(cell: &Rc<RefCell<Option<Bounds<Pixels>>>>, stops: &[f32], x: Pixels) -> usize {
    if let Some(b) = *cell.borrow() {
            let local = (x - b.origin.x).as_f32().clamp(0.0, b.size.width.as_f32());
        let mut best = 0;
        let mut best_d = f32::MAX;
        for (i, &s) in stops.iter().enumerate() {
            let d = (s - local).abs();
            if d < best_d {
                best_d = d;
                best = i;
            }
        }
        best
    } else {
        2
    }
}

fn tool_row(name: &str, detail: &str, extra: &str) -> gpui_kit::Div {
    div()
        .flex()
        .flex_row()
        .items_center()
        .gap(px(8.))
        .font_family("JetBrains Mono")
        .text_size(px(11.))
        .child(div().text_color(theme::ACCENT).child(name.to_string()))
        .child(
            div()
                .flex_1()
                .text_color(theme::MUTED)
                .child(detail.to_string()),
        )
        .child(div().text_color(theme::MUTED).child(extra.to_string()))
}

fn paint_quad_at(
    origin: gpui_kit::Point<Pixels>,
    w: Pixels,
    h: Pixels,
    r: f32,
    color: Hsla,
    window: &mut Window,
) {
    window.paint_quad(gpui_kit::PaintQuad {
        bounds: Bounds::new(origin, gpui_kit::size(w, h)),
        corner_radii: Corners::all(px(r)),
        background: color.into(),
        border_widths: Edges::all(px(0.0)),
        border_color: Hsla::default(),
        border_style: BorderStyle::Solid,
    });
}

fn paint_liquid_bar(bounds: Bounds<Pixels>, progress: f32, window: &mut Window) {
    let w = bounds.size.width;
    let h = bounds.size.height;
    let ox = bounds.origin.x;
    let oy = bounds.origin.y;
    paint_quad_at(
        point(ox, oy),
        w,
        h,
        7.0,
        Hsla::from(theme::SURFACE_2),
        window,
    );
    let fw = (w * progress).max(if progress > 0.0 {
        px(8.0)
    } else {
        px(0.0)
    });
    if fw > px(0.0) {
        paint_quad_at(
            point(ox, oy),
            fw,
            h,
            7.0,
            Hsla::from(theme::ACCENT),
            window,
        );
        // Surface wave: a sine crest along the fill's top edge.
        let mut b = PathBuilder::fill();
        let steps = 24;
        b.move_to(point(ox, oy + h));
        b.line_to(point(ox, oy + px(2.0)));
        for i in 0..=steps {
            let xf = fw.as_f32() * i as f32 / steps as f32;
            let y = 2.0 + 1.5 * (xf * 0.35 + progress * 12.0).sin();
            b.line_to(point(ox + px(xf), oy + px(y)));
        }
        b.line_to(point(ox + fw, oy + h));
        b.close();
        if let Ok(path) = b.build() {
            window.paint_path(path, Hsla::from(theme::ACCENT));
        }
        // Meniscus: a bright tip at the wet edge.
        let mut b = PathBuilder::fill();
        let tip = ox + fw;
        let mid = oy + h / 2.0;
        b.move_to(point(tip - px(3.0), mid));
        b.arc_to(
            point(px(3.0), px(3.0)),
            px(0.0),
            false,
            true,
            point(tip + px(3.0), mid),
        );
        b.arc_to(
            point(px(3.0), px(3.0)),
            px(0.0),
            false,
            true,
            point(tip - px(3.0), mid),
        );
        b.close();
        if let Ok(path) = b.build() {
            window.paint_path(path, Hsla::from(theme::TEXT));
        }
    }
}

fn paint_ring(bounds: Bounds<Pixels>, frac: f32, window: &mut Window) {
    let cx0 = bounds.origin.x + bounds.size.width / 2.0;
    let cy0 = bounds.origin.y + bounds.size.height / 2.0;
    let r = (bounds.size.width.min(bounds.size.height) / 2.0 - px(4.0)).max(px(1.0));
    let mut arc = |start_deg: f32, sweep_deg: f32, color: Hsla, width: f32| {
        let mut b = PathBuilder::stroke(px(width));
        let p = |deg: f32| {
            let a = deg.to_radians();
            point(cx0 + r * a.cos(), cy0 + r * a.sin())
        };
        b.move_to(p(start_deg));
        // Split sweeps over 180° so the renderer keeps them round.
        let mut d = start_deg;
        while sweep_deg - (d - start_deg) > 1.0 {
            let step = (start_deg + sweep_deg - d).min(170.0);
            b.arc_to(point(r, r), px(0.0), step > 180.0, true, p(d + step));
            d += step;
        }
        if let Ok(path) = b.build() {
            window.paint_path(path, color);
        }
    };
    arc(0.0, 360.0, Hsla::from(theme::BORDER), 6.0);
    arc(-90.0, 360.0 * frac, Hsla::from(theme::ACCENT), 6.0);
}

fn paint_effort(
    bounds: Bounds<Pixels>,
    geo: &EffortGeometry,
    stops: &[f32],
    window: &mut Window,
) {
    let ox = bounds.origin.x;
    let oy = bounds.origin.y;
    let at = |x: f32, y: f32| point(ox + px(x), oy + px(y));
    // Track.
    window.paint_quad(gpui_kit::PaintQuad {
        bounds: Bounds::new(
            point(ox + px(14.0), oy + px(14.0)),
            gpui_kit::size(bounds.size.width - px(28.0), px(2.0)),
        ),
        corner_radii: Corners::all(px(1.0)),
        background: Hsla::from(theme::BORDER).into(),
        border_widths: Edges::all(px(0.0)),
        border_color: Hsla::default(),
        border_style: BorderStyle::Solid,
    });
    // Wash body + rim.
    paint_segs_at(
        &geo.wash_body,
        ox,
        oy,
        Hsla::from(theme::ACCENT),
        window,
        0.18,
    );
    paint_stroke_at(
        &geo.wash_rim,
        ox,
        oy,
        Hsla::from(theme::ACCENT),
        window,
        geo.wash_alpha,
    );
    // Neck.
    paint_segs_at(&geo.neck, ox, oy, Hsla::from(theme::ACCENT), window, 1.0);
    // Bead: an ellipse with the squash/stretch, plus the droplet tip.
    // Bead: an ellipse with the squash/stretch at the thumb.
    let r = 9.0 * geo.sx.max(0.5);
    let rx = r * geo.sx.max(0.5);
    let ry = r * geo.sy.max(0.5);
    paint_bead(ox, oy, geo, rx, ry, window);
    // Stops: wet ones fill.
    for (i, &sx) in stops.iter().enumerate() {
        let wet = geo.wet.get(i).copied().unwrap_or(false);
        let mut b = PathBuilder::fill();
        let c = at(sx, 15.0);
        b.move_to(point(c.x - px(3.0), c.y));
        b.arc_to(
            point(px(3.0), px(3.0)),
            px(0.0),
            false,
            true,
            point(c.x + px(3.0), c.y),
        );
        b.arc_to(
            point(px(3.0), px(3.0)),
            px(0.0),
            false,
            true,
            point(c.x - px(3.0), c.y),
        );
        b.close();
        if let Ok(path) = b.build() {
            window.paint_path(
                path,
                if wet {
                    Hsla::from(theme::ACCENT)
                } else {
                    Hsla::from(theme::BORDER)
                },
            );
        }
    }
}

fn paint_bead(
    ox: Pixels,
    oy: Pixels,
    geo: &EffortGeometry,
    rx: f32,
    ry: f32,
    window: &mut Window,
) {
    // Bead centre: the thumb; the neck already joins it to the droplet tip.
    let cx = ox + px(geo.thumb_x);
    let cy = oy + px(15.0);
    let mut b = PathBuilder::fill();
    b.move_to(point(cx - px(rx), cy));
    b.arc_to(
        point(px(rx), px(ry)),
        px(0.0),
        false,
        true,
        point(cx + px(rx), cy),
    );
    b.arc_to(
        point(px(rx), px(ry)),
        px(0.0),
        false,
        true,
        point(cx - px(rx), cy),
    );
    b.close();
    if let Ok(path) = b.build() {
        window.paint_path(path, Hsla::from(theme::TEXT));
    }
}


fn paint_segs_at(
    segs: &[Seg],
    ox: Pixels,
    oy: Pixels,
    color: Hsla,
    window: &mut Window,
    alpha: f32,
) {
    if segs.is_empty() {
        return;
    }
    let mut b = PathBuilder::fill();
    for s in segs {
        match *s {
            Seg::M(x, y) => b.move_to(point(ox + px(x), oy + px(y))),
            Seg::L(x, y) => b.line_to(point(ox + px(x), oy + px(y))),
            Seg::C(a, bb, c, d, x, y) => b.cubic_bezier_to(
                point(ox + px(x), oy + px(y)),
                point(ox + px(a), oy + px(bb)),
                point(ox + px(c), oy + px(d)),
            ),
            Seg::A(rx, ry, rot, large, sweep, x, y) => b.arc_to(
                point(px(rx), px(ry)),
                px(rot),
                large,
                sweep,
                point(ox + px(x), oy + px(y)),
            ),
            Seg::Z => b.close(),
        }
    }
    if let Ok(path) = b.build() {
        let mut c = color;
        c.a *= alpha;
        window.paint_path(path, c);
    }
}

fn paint_stroke_at(
    segs: &[Seg],
    ox: Pixels,
    oy: Pixels,
    color: Hsla,
    window: &mut Window,
    alpha: f32,
) {
    if segs.is_empty() {
        return;
    }
    let mut b = PathBuilder::stroke(px(1.5));
    for s in segs {
        match *s {
            Seg::M(x, y) => b.move_to(point(ox + px(x), oy + px(y))),
            Seg::L(x, y) => b.line_to(point(ox + px(x), oy + px(y))),
            Seg::C(a, bb, c, d, x, y) => b.cubic_bezier_to(
                point(ox + px(x), oy + px(y)),
                point(ox + px(a), oy + px(bb)),
                point(ox + px(c), oy + px(d)),
            ),
            Seg::A(rx, ry, rot, large, sweep, x, y) => b.arc_to(
                point(px(rx), px(ry)),
                px(rot),
                large,
                sweep,
                point(ox + px(x), oy + px(y)),
            ),
            Seg::Z => b.close(),
        }
    }
    if let Ok(path) = b.build() {
        let mut c = color;
        c.a *= alpha;
        window.paint_path(path, c);
    }
}
