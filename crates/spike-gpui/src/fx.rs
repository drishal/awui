// Right-column part 2 + overlays: approval stack with exits, queue-glide
// FLIP flight, popup morph, ripples. Honest managers: leaving lists for
// exits (height collapse glides the rest up), measured anchors for flights,
// manual progress drivers on the pasted awui curves.
use std::cell::RefCell;
use std::rc::Rc;

use gpui_kit::{
    App, Bounds, Context, FocusHandle, InteractiveElement, IntoElement, MouseButton,
    ParentElement, Pixels, Point, Role, Stateful, StatefulInteractiveElement, Styled, WeakEntity,
    Window, canvas, div, point, px,
};

use crate::app::Demo;
use crate::motion;
use crate::theme;

pub struct Approval {
    pub title: String,
    pub detail: String,
}

struct Leaving {
    approval: Approval,
    t: f32,
    approved: bool,
}

struct Flight {
    t: f32,
    from: Bounds<Pixels>,
    to: Bounds<Pixels>,
}

#[derive(Clone, Copy)]
pub struct Ripple {
    pos: Point<Pixels>,
    t: f32,
}

pub struct Fx {
    pub approvals: Vec<Approval>,
    leaving: Vec<Leaving>,
    flight: Option<Flight>,
    pub flight_done: bool,
    pub popup_open: bool,
    popup_t: f32,
    ripples: Vec<Ripple>,
    pub pill_bounds: Rc<RefCell<Option<Bounds<Pixels>>>>,
    pub msg_bounds: Rc<RefCell<Option<Bounds<Pixels>>>>,
    pub btn_bounds: Rc<RefCell<Option<Bounds<Pixels>>>>,
    pub overlay_bounds: Rc<RefCell<Option<Bounds<Pixels>>>>,
    focus_btns: Vec<FocusHandle>,
    focus_queue: FocusHandle,
    focus_model: FocusHandle,
}

impl Fx {
    pub fn new(cx: &mut Context<Demo>) -> Self {
        Fx {
            approvals: vec![
                Approval {
                    title: "write tests".into(),
                    detail: "vitest run turns.spec".into(),
                },
                Approval {
                    title: "edit file".into(),
                    detail: "src/web/turns.ts +12 −3".into(),
                },
                Approval {
                    title: "run command".into(),
                    detail: "npm run typecheck".into(),
                },
            ],
            leaving: Vec::new(),
            flight: None,
            flight_done: false,
            popup_open: false,
            popup_t: 0.0,
            ripples: Vec::new(),
            pill_bounds: Rc::new(RefCell::new(None)),
            msg_bounds: Rc::new(RefCell::new(None)),
            btn_bounds: Rc::new(RefCell::new(None)),
            overlay_bounds: Rc::new(RefCell::new(None)),
            focus_btns: (0..6).map(|_| cx.focus_handle()).collect(),
            focus_queue: cx.focus_handle(),
            focus_model: cx.focus_handle(),
        }
    }

    /// Advance the exits, the flight, the popup and the ripples. Returns true when a frame would
    /// differ from the last one, which is what keeps the app from repainting an idle screen.
    pub fn tick(&mut self, dt: f32, reduced: bool) -> bool {
        let before = (self.leaving.len(), self.flight.is_some(), self.ripples.len(), self.popup_t, self.approvals.len());
        if reduced {
            self.leaving.clear();
            self.ripples.clear();
            if self.flight.is_some() {
                self.flight = None;
                self.flight_done = true;
            }
            self.popup_t = if self.popup_open { 1.0 } else { 0.0 };
            return before
                != (self.leaving.len(), self.flight.is_some(), self.ripples.len(), self.popup_t, self.approvals.len());
        }
        self.leaving.retain_mut(|l| {
            l.t += dt / 0.22;
            l.t < 1.0
        });
        if let Some(f) = &mut self.flight {
            f.t += dt / motion::DUR_SPRING_S;
            if f.t >= 1.0 {
                self.flight = None;
                self.flight_done = true;
            }
        }
        let target = if self.popup_open { 1.0 } else { 0.0 };
        self.popup_t += (target - self.popup_t).clamp(-dt / 0.18, dt / 0.18);
        self.popup_t = self.popup_t.clamp(0.0, 1.0);
        self.ripples.retain_mut(|r| {
            r.t += dt / 0.5;
            r.t < 1.0
        });
        before != (self.leaving.len(), self.flight.is_some(), self.ripples.len(), self.popup_t, self.approvals.len())
    }

    pub fn decide(&mut self, ix: usize, approved: bool, at: Point<Pixels>, reduced: bool) {
        if ix >= self.approvals.len() {
            return;
        }
        let approval = self.approvals.remove(ix);
        if reduced {
            return;
        }
        self.leaving.push(Leaving {
            approval,
            t: 0.0,
            approved,
        });
        self.ripples.push(Ripple { pos: at, t: 0.0 });
    }

    pub fn start_flight(&mut self, reduced: bool) {
        let (from, to) = (*self.pill_bounds.borrow(), *self.msg_bounds.borrow());
        match (from, to) {
            (Some(from), Some(to)) if !reduced => {
                self.flight = Some(Flight { t: 0.0, from, to });
            }
            _ => {
                // Anchors unmeasured or reduced motion: arrive at once.
                self.flight_done = true;
            }
        }
    }

    pub fn toggle_popup(&mut self) {
        self.popup_open = !self.popup_open;
    }

    pub fn close_popup(&mut self) {
        self.popup_open = false;
    }

    pub fn take_flight_done(&mut self) -> bool {
        let done = self.flight_done;
        self.flight_done = false;
        done
    }
    pub fn anchor(cell: Rc<RefCell<Option<Bounds<Pixels>>>>) -> gpui_kit::AnyElement {
        canvas(
            move |bounds: Bounds<Pixels>, _window: &mut Window, _cx: &mut App| {
                *cell.borrow_mut() = Some(bounds);
                bounds
            },
            |_, _, _, _| {},
        )
        .w(px(1.))
        .h(px(1.))
        .into_any_element()
    }

    fn approval_row(
        &self,
        weak: WeakEntity<Demo>,
        ix: usize,
        title: &str,
        detail: &str,
        height: f32,
        opacity: f32,
        tag: Option<&str>,
    ) -> gpui_kit::Div {
        let w1 = weak.clone();
        let w2 = weak.clone();
        div()
            .w_full()
            .h(px(height))
            .overflow_hidden()
            .opacity(opacity)
            .child(
                div()
                    .w_full()
                    .h(px(96.))
                    .rounded(px(8.))
                    .bg(theme::SURFACE)
                    .border_1()
                    .border_color(theme::BORDER)
                    .p(px(8.))
                    .flex()
                    .flex_col()
                    .gap(px(6.))
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .child(
                                div()
                                    .flex_1()
                                    .font_family("Inter")
                                    .text_size(px(12.))
                                    .text_color(theme::TEXT)
                                    .child(title.to_string()),
                            )
                            .child(
                                div()
                                    .font_family("JetBrains Mono")
                                    .text_size(px(10.))
                                    .text_color(theme::MUTED)
                                    .child(tag.unwrap_or("needs you").to_string()),
                            ),
                    )
                    .child(
                        div()
                            .font_family("JetBrains Mono")
                            .text_size(px(11.))
                            .text_color(theme::MUTED)
                            .child(detail.to_string()),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .gap(px(8.))
                            .child(ripple_btn(
                                "Approve",
                                &w1,
                                ix,
                                true,
                                ix.checked_mul(2)
                                    .and_then(|i| self.focus_btns.get(i)),
                            ))
                            .child(ripple_btn(
                                "Deny",
                                &w2,
                                ix,
                                false,
                                ix.checked_mul(2)
                                    .and_then(|i| self.focus_btns.get(i + 1)),
                            )),
                    ),
            )
    }

    /// The approval stack: live cards plus cards exiting with fade + collapse.
    /// The collapse re-lays the stack every frame, so the rest glide up.
    pub fn render_stack(&self, weak: WeakEntity<Demo>) -> Stateful<gpui_kit::Div> {
        let mut col = div()
            .id("approvals")
            .flex()
            .flex_col()
            .gap(px(8.));
        for (ix, a) in self.approvals.iter().enumerate() {
            col = col.child(self.approval_row(
                weak.clone(),
                ix,
                &a.title.clone(),
                &a.detail.clone(),
                96.0,
                1.0,
                None,
            ));
        }
        for l in &self.leaving {
            let e = motion::awui_ease_out(l.t.clamp(0.0, 1.0));
            let tag = if l.approved { "approved" } else { "denied" };
            col = col.child(self.approval_row(
                weak.clone(),
                usize::MAX,
                &l.approval.title.clone(),
                &l.approval.detail.clone(),
                96.0 * (1.0 - e),
                1.0 - l.t.clamp(0.0, 1.0),
                Some(tag),
            ));
        }
        col
    }

    /// The queued-prompt pill (lives in the composer) and the popup button.
    pub fn queue_pill(&self, weak: WeakEntity<Demo>) -> gpui_kit::Div {
        let w = weak.clone();
        let cell = self.pill_bounds.clone();
        div()
            .flex()
            .flex_row()
            .items_center()
            .gap(px(4.))
            .child(Self::anchor(cell))
            .child(
                div()
                    .id("queue-pill")
                    .track_focus(&self.focus_queue)
                    .tab_index(0)
                    .role(Role::Button)
                    .aria_label("queued prompt. Activate to fly it into the transcript.")
                    .focus(|s| s.border_color(theme::ACCENT))
                    .font_family("JetBrains Mono")
                    .text_size(px(10.))
                    .text_color(theme::ACCENT)
                    .border_1()
                    .border_color(theme::BORDER)
                    .rounded(px(10.))
                    .px(px(8.))
                    .py(px(3.))
                    .child("queued prompt".to_string())
                    .on_key_down({
                        let w = weak.clone();
                        move |event, _, cx| {
                            if event.keystroke.key == " " || event.keystroke.key == "enter" {
                                w.update(cx, |d: &mut Demo, _| {
                                    let reduced = d.reduced_motion;
                                    d.fx.start_flight(reduced);
                                })
                                .ok();
                            }
                        }
                    }),
            )
            .on_mouse_down(MouseButton::Left, move |_, _, cx| {
                w.update(cx, |d: &mut Demo, _| {
                    let reduced = d.reduced_motion;
                    d.fx.start_flight(reduced);
                })
                .ok();
            })
    }

    pub fn popup_btn(&self, weak: WeakEntity<Demo>) -> gpui_kit::Div {
        let w = weak.clone();
        let cell = self.btn_bounds.clone();
        div()
            .flex()
            .flex_row()
            .items_center()
            .gap(px(4.))
            .child(Self::anchor(cell))
            .child(
                div()
                    .id("model-btn")
                    .track_focus(&self.focus_model)
                    .tab_index(0)
                    .role(Role::Button)
                    .aria_label("model menu. Activate to open.")
                    .aria_keyshortcuts("Enter")
                    .focus(|s| s.border_color(theme::ACCENT))
                    .font_family("Inter")
                    .text_size(px(11.))
                    .text_color(theme::TEXT_2)
                    .bg(theme::SURFACE)
                    .border_1()
                    .border_color(theme::BORDER)
                    .rounded(px(6.))
                    .px(px(10.))
                    .py(px(5.))
                    .child("model ▾".to_string())
                    .on_key_down({
                        let w = weak.clone();
                        move |event, _, cx| {
                            if event.keystroke.key == " " || event.keystroke.key == "enter" {
                                w.update(cx, |d: &mut Demo, _| d.fx.toggle_popup())
                                    .ok();
                            }
                        }
                    }),
            )
            .on_mouse_down(MouseButton::Left, move |_, _, cx| {
                w.update(cx, |d: &mut Demo, _| d.fx.toggle_popup())
                    .ok();
            })
    }
    /// Overlays: the queue flight, the popup morph, the ripple wash.
    /// Plain divs without handlers draw no hitboxes, so clicks pass through.
    pub fn render_overlays(&self, weak: WeakEntity<Demo>) -> gpui_kit::Div {
        let origin = self
            .overlay_bounds
            .borrow()
            .map(|b| b.origin)
            .unwrap_or(point(px(0.), px(0.)));
        let mut layer = div()
            .absolute()
            .inset_0()
            .child(Self::anchor(self.overlay_bounds.clone()));
        if let Some(f) = &self.flight {
            let e = motion::awui_spring(f.t.clamp(0.0, 1.0));
            let lerp = |a: Pixels, b: Pixels| a + (b - a) * e;
            let ox = lerp(f.from.origin.x, f.to.origin.x);
            let oy = lerp(f.from.origin.y, f.to.origin.y);
            let w = lerp(f.from.size.width, f.to.size.width.max(px(220.)));
            let alpha = if f.t < 0.2 {
                f.t / 0.2
            } else if f.t > 0.8 {
                (1.0 - f.t) / 0.2
            } else {
                1.0
            };
            layer = layer.child(
                div()
                    .absolute()
                    .left(ox - origin.x)
                    .top(oy - origin.y)
                    .w(w)
                    .rounded(px(8.))
                    .bg(theme::SURFACE)
                    .border_1()
                    .border_color(theme::ACCENT)
                    .opacity(alpha.clamp(0.0, 1.0))
                    .p(px(8.))
                    .font_family("Inter")
                    .text_size(px(12.))
                    .text_color(theme::TEXT)
                    .child("queued prompt".to_string()),
            );
        }
        if self.popup_t > 0.0 {
            let e = motion::awui_spring(self.popup_t);
            if let Some(bb) = *self.btn_bounds.borrow() {
                let w = bb.size.width + (px(240.) - bb.size.width) * e;
                layer = layer.child(
                    div()
                        .absolute()
                        .left(bb.origin.x - origin.x)
                        .top(bb.origin.y + bb.size.height + px(6.) - px(8.) * (1.0 - e))
                        .w(w)
                        .rounded(px(8.))
                        .bg(theme::SURFACE)
                        .border_1()
                        .border_color(theme::BORDER)
                        .opacity(e.clamp(0.0, 1.0))
                        .p(px(6.))
                        .flex()
                        .flex_col()
                        .child(popup_row("gpt-5.5", weak.clone(), 0))
                        .child(popup_row("claude-opus", weak.clone(), 1))
                        .child(popup_row("grok-4", weak, 2)),
                );
            }
        }
        if !self.ripples.is_empty() {
            let ripples = self.ripples.clone();
            layer = layer.child(
                canvas(
                    move |bounds: Bounds<Pixels>, _window: &mut Window, _cx: &mut App| bounds,
                    move |bounds: Bounds<Pixels>,
                          _state: Bounds<Pixels>,
                          window: &mut Window,
                          _cx: &mut App| {
                        use gpui_kit::PathBuilder;
                        for r in &ripples {
                            let rel_x = r.pos.x - bounds.origin.x;
                            let rel_y = r.pos.y - bounds.origin.y;
                            let rad = 8.0 + r.t * 110.0;
                            let mut b = PathBuilder::fill();
                            b.move_to(point(
                                bounds.origin.x + rel_x - px(rad),
                                bounds.origin.y + rel_y,
                            ));
                            b.arc_to(
                                point(px(rad), px(rad)),
                                px(0.0),
                                false,
                                true,
                                point(
                                    bounds.origin.x + rel_x + px(rad),
                                    bounds.origin.y + rel_y,
                                ),
                            );
                            b.arc_to(
                                point(px(rad), px(rad)),
                                px(0.0),
                                false,
                                true,
                                point(
                                    bounds.origin.x + rel_x - px(rad),
                                    bounds.origin.y + rel_y,
                                ),
                            );
                            b.close();
                            if let Ok(path) = b.build() {
                                let mut c: gpui_kit::Hsla = theme::ACCENT.into();
                                c.a *= (1.0 - r.t) * 0.25;
                                window.paint_path(path, c);
                            }
                        }
                    },
                )
                .size_full(),
            );
        }
        let _ = weak;
        layer
    }
}

fn ripple_btn(
    label: &str,
    weak: &WeakEntity<Demo>,
    ix: usize,
    approved: bool,
    focus: Option<&FocusHandle>,
) -> Stateful<gpui_kit::Div> {
    let w = weak.clone();
    let w2 = weak.clone();
    let mut btn: Stateful<gpui_kit::Div> = div()
        .id(format!("btn-{ix}-{approved}"))
        .font_family("Inter")
        .text_size(px(11.))
        .text_color(if approved { theme::OK } else { theme::DANGER })
        .border_1()
        .border_color(theme::BORDER)
        .rounded(px(6.))
        .px(px(12.))
        .py(px(5.))
        .child(label.to_string());
    btn = btn.on_mouse_down(MouseButton::Left, move |event, _, cx| {
        let at = event.position;
        w.update(cx, |d: &mut Demo, _| {
            let reduced = d.reduced_motion;
            d.fx.decide(ix, approved, at, reduced);
        })
        .ok();
    });
    if let Some(handle) = focus {
        let verb = if approved { "approve" } else { "deny" };
        btn = btn
            .track_focus(handle)
            .tab_index(0)
            .role(Role::Button)
            .aria_label(format!("{verb} request"))
            .focus(|s| s.border_color(theme::ACCENT))
            .on_key_down(move |event, _, cx| {
                if event.keystroke.key == " " || event.keystroke.key == "enter" {
                    w2.update(cx, |d: &mut Demo, _| {
                        let r = d.reduced_motion;
                        d.fx.decide(ix, approved, point(px(0.), px(0.)), r);
                    })
                    .ok();
                }
            });
    }
    btn
}

fn popup_row(label: &str, weak: WeakEntity<Demo>, _ix: usize) -> gpui_kit::Div {
    div()
        .font_family("Inter")
        .text_size(px(12.))
        .text_color(theme::TEXT_2)
        .rounded(px(4.))
        .px(px(8.))
        .py(px(6.))
        .child(label.to_string())
        .on_mouse_down(MouseButton::Left, move |_, _, cx| {
            weak
                .update(cx, |d: &mut Demo, _| d.fx.close_popup())
                .ok();
        })
}
