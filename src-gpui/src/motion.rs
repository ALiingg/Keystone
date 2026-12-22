//! Argus-inspired Fluent motion engine for Keystone:
//! - Exact Windows 11 Fluent cubic-bezier curves from Argus `theme.rs`
//! - Hover & swap icon micro-interactions ported from Argus `icon_motion.rs`
//! - Indeterminate Fluent progress sweep bar & smooth arc spinner from Argus `dialogs.rs` / `widgets.rs`
//! - Keyed property transitions powered by `gpui_kit::base::motion::transition`

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::f32::consts::PI;
use std::rc::Rc;
use std::time::{Duration, Instant};

use gpui_kit::base::motion::{Transition, TransitionId, transition};
use gpui_kit::component::{Icon, IconName};
use gpui_kit::*;

/// Solve cubic-bezier(x1, y1, x2, y2) at parameter t ∈ [0, 1] via binary search.
/// Identical to Argus `src-gpui/src/frontend/theme.rs`.
pub fn bezier(x1: f32, y1: f32, x2: f32, y2: f32, t: f32) -> f32 {
    if t <= 0.0 {
        return 0.0;
    }
    if t >= 1.0 {
        return 1.0;
    }
    let curve = |p1: f32, p2: f32, u: f32| {
        let inv = 1.0 - u;
        3.0 * inv * inv * u * p1 + 3.0 * inv * u * u * p2 + u * u * u
    };
    let mut low = 0.0f32;
    let mut high = 1.0f32;
    for _ in 0..14 {
        let mid = (low + high) * 0.5;
        if curve(x1, x2, mid) < t {
            low = mid;
        } else {
            high = mid;
        }
    }
    curve(y1, y2, (low + high) * 0.5)
}

/// Fluent decelerating entrance curve (Argus `ease_out`).
pub fn ease_out(t: f32) -> f32 {
    bezier(0.1, 0.9, 0.2, 1.0, t)
}

/// Page entrance slide curve — smooth ease-out cubic (Argus `ease_enter`).
pub fn ease_enter(t: f32) -> f32 {
    bezier(0.33, 1.0, 0.68, 1.0, t)
}

/// Fluent smooth move curve between two positions (Argus `ease_move`).
pub fn ease_move(t: f32) -> f32 {
    bezier(0.33, 0.0, 0.1, 1.0, t)
}

/// Subtle overshoot curve for icon swaps & tactile pop-ins.
pub fn ease_overshoot(t: f32) -> f32 {
    bezier(0.34, 1.56, 0.64, 1.0, t)
}

/// Out quickly and back to rest: 0 at both ends, 1 near t = 0.2.
pub fn there_and_back(t: f32) -> f32 {
    (PI * ease_enter(t)).sin()
}

pub fn fluent(ms: u64, curve: fn(f32) -> f32) -> Transition {
    Transition::new(Duration::from_millis(ms)).ease(curve)
}

/// Convenience helper for smooth keyed float/pixel transitions respecting reduced-motion.
pub fn animate_f32(
    id: impl Into<TransitionId>,
    target: f32,
    ms: u64,
    curve: fn(f32) -> f32,
    reduced: bool,
    window: &mut Window,
    cx: &mut App,
) -> f32 {
    let policy = if reduced {
        Transition::new(Duration::ZERO)
    } else {
        fluent(ms, curve)
    };
    transition(id, target, policy, window, cx)
}

// ── Argus Icon Micro-Interactions ────────────────────────────────────────────

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum IconMotionKind {
    Spin(f32),
    Swing(f32),
    Nudge(f32, f32),
    Pop,
    Enter,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct IconPose {
    pub scale: (f32, f32),
    pub turn: f32,
    pub shift: (f32, f32),
    pub alpha: f32,
}

impl IconPose {
    const REST: Self = Self {
        scale: (1.0, 1.0),
        turn: 0.0,
        shift: (0.0, 0.0),
        alpha: 1.0,
    };
}

impl IconMotionKind {
    pub fn duration(self) -> Duration {
        Duration::from_millis(match self {
            Self::Spin(deg) if deg.abs() >= 180.0 => 600,
            Self::Spin(_) => 420,
            Self::Swing(_) => 440,
            Self::Nudge(..) => 400,
            Self::Pop => 320,
            Self::Enter => 260,
        })
    }

    pub fn played(self, since: Option<Instant>, now: Instant) -> Option<f32> {
        let t = now.saturating_duration_since(since?).as_secs_f32() / self.duration().as_secs_f32();
        (t < 1.0).then_some(t)
    }

    pub fn pose(self, t: f32) -> IconPose {
        if t >= 1.0 {
            return IconPose::REST;
        }
        let t = t.max(0.0);
        match self {
            Self::Spin(deg) => IconPose {
                turn: deg.to_radians() * (1.0 - ease_move(t)),
                ..IconPose::REST
            },
            Self::Swing(deg) => IconPose {
                turn: deg.to_radians() * there_and_back(t),
                ..IconPose::REST
            },
            Self::Nudge(x, y) => {
                let far = there_and_back(t);
                IconPose {
                    shift: (x * far, y * far),
                    ..IconPose::REST
                }
            }
            Self::Pop => {
                let s = 1.0 + 0.14 * there_and_back(t);
                IconPose {
                    scale: (s, s),
                    ..IconPose::REST
                }
            }
            Self::Enter => {
                let s = 0.62 + 0.38 * ease_overshoot(t);
                IconPose {
                    scale: (s, s),
                    alpha: ease_out((t / 0.5).min(1.0)),
                    ..IconPose::REST
                }
            }
        }
    }
}

struct IconPlay {
    plays: u64,
    since: Option<Instant>,
    tag: &'static str,
    entered: bool,
}

#[derive(Clone, Default)]
pub struct IconMotions {
    plays: Rc<RefCell<HashMap<SharedString, IconPlay>>>,
    reduced: Rc<Cell<bool>>,
}

impl IconMotions {
    pub fn set_reduced(&self, reduced: bool) {
        self.reduced.set(reduced);
    }

    /// Trigger a hover micro-motion for a control key.
    pub fn trigger(&self, key: &SharedString) {
        if self.reduced.get() {
            return;
        }
        if let Some(play) = self.plays.borrow_mut().get_mut(key) {
            play.plays += 1;
            play.since = Some(Instant::now());
            play.entered = false;
        }
    }

    /// Render an icon with Argus-style hover & swap motion.
    pub fn render_icon(
        &self,
        key: impl Into<SharedString>,
        tag: &'static str,
        icon: IconName,
        motion_kind: IconMotionKind,
        color: Rgba,
        icon_size: Pixels,
    ) -> AnyElement {
        let key = key.into();
        let reduced = self.reduced.get();
        let (plays, entered, since) = {
            let mut map = self.plays.borrow_mut();
            if map.len() > 256 && !map.contains_key(&key) {
                map.clear();
            }
            let play = map.entry(key.clone()).or_insert(IconPlay {
                plays: 0,
                since: None,
                tag,
                entered: false,
            });
            if play.tag != tag {
                play.tag = tag;
                if !reduced {
                    play.plays += 1;
                    play.since = Some(Instant::now());
                    play.entered = true;
                }
            }
            (play.plays, play.entered, play.since)
        };

        let active_motion = if entered {
            IconMotionKind::Enter
        } else {
            motion_kind
        };
        let glyph = Icon::new(icon).size(icon_size).text_color(color);

        let now = Instant::now();
        let Some(since) = since.filter(|&at| !reduced && active_motion.played(Some(at), now).is_some())
        else {
            return glyph.into_any_element();
        };

        glyph
            .with_animation(
                ElementId::NamedInteger(format!("icon-m-{key}").into(), plays),
                Animation::new(active_motion.duration()),
                move |glyph, _| {
                    let t = active_motion.played(Some(since), Instant::now()).unwrap_or(1.0);
                    let pose = active_motion.pose(t);
                    if pose == IconPose::REST {
                        return glyph;
                    }
                    let glyph = glyph.transform(
                        Transformation::scale(size(pose.scale.0, pose.scale.1))
                            .with_rotation(radians(pose.turn))
                            .with_translation(point(px(pose.shift.0), px(pose.shift.1))),
                    );
                    if pose.alpha < 1.0 {
                        glyph.text_color(Hsla::from(color).opacity(pose.alpha))
                    } else {
                        glyph
                    }
                },
            )
            .into_any_element()
    }

    /// Overlay hover probe that triggers `self.trigger(key)` when pointer enters.
    pub fn hover_probe(&self, key: impl Into<SharedString>) -> Stateful<Div> {
        let key = key.into();
        let motions = self.clone();
        div()
            .id(SharedString::from(format!("probe-{key}")))
            .absolute()
            .inset_0()
            .on_hover(move |hovered, _, _| {
                if *hovered {
                    motions.trigger(&key);
                }
            })
    }
}

// ── Argus Indeterminate Fluent Sweep Bar & Breathing Status Dot ──────────────

/// Argus-style indeterminate Fluent progress sweep bar (2.5px tall, 1400ms cycle).
pub fn progress_sweep_bar(id: impl Into<ElementId>, accent: Rgba) -> impl IntoElement {
    div()
        .w_full()
        .h(px(2.5))
        .overflow_hidden()
        .relative()
        .bg(Hsla {
            a: 0.14,
            ..Hsla::from(accent)
        })
        .child(
            div()
                .absolute()
                .top_0()
                .bottom_0()
                .w(relative(0.38))
                .rounded_full()
                .bg(accent)
                .with_animation(
                    id,
                    Animation::new(Duration::from_millis(1350))
                        .repeat()
                        .with_easing(ease_move),
                    |bar, delta| bar.left(relative(-0.4 + 1.42 * delta)),
                ),
        )
}

/// Soft breathing indicator dot (for active tunnels, live terminal, pending approvals).
pub fn breathing_dot(id: impl Into<ElementId>, color: Rgba, active: bool) -> impl IntoElement {
    if !active {
        return div()
            .size(px(7.))
            .rounded_full()
            .bg(color)
            .into_any_element();
    }
    div()
        .relative()
        .size(px(10.))
        .flex()
        .items_center()
        .justify_center()
        .child(
            div()
                .absolute()
                .size(px(10.))
                .rounded_full()
                .bg(color)
                .with_animation(
                    id,
                    Animation::new(Duration::from_millis(1700)).repeat(),
                    |halo, delta| {
                        let pulse = (PI * delta).sin();
                        halo.opacity(0.45 * (1.0 - delta))
                            .size(px(6. + 8. * pulse))
                    },
                ),
        )
        .child(div().size(px(6.)).rounded_full().bg(color))
        .into_any_element()
}
