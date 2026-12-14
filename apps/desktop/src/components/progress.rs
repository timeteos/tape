//! How far something is: rings and spinners, a download's completion, bars
//! with what they count, and the share they draw.

use std::f32::consts::PI;
use std::time::Duration;

use gpui::prelude::*;
use gpui::{
    Animation, AnimationExt, Bounds, Div, ElementId, PathBuilder, Pixels, Point, Rgba, Window,
    canvas, div, point, px, relative,
};

use crate::components::ui::{h_flex, icon, mono};
use crate::icons::Icon;
use crate::theme::theme;

const STROKE: f32 = 1.6;

/// The share done, 0 to 1; 0 when there is nothing to do.
pub(crate) fn fraction(done: u64, total: u64) -> f32 {
    if total == 0 {
        0.0
    } else {
        (done as f64 / total as f64).clamp(0.0, 1.0) as f32
    }
}

/// A bar of `height` pixels filled to `share` (0 to 1) in `color`.
pub(crate) fn progress_bar(height: f32, share: f32, color: Rgba) -> Div {
    div()
        .w_full()
        .h(px(height))
        .rounded_sm()
        .bg(theme().divider)
        .child(div().h_full().rounded_sm().bg(color).w(relative(share)))
}

/// What a bar counts, and how far it is: "Covers   12 of 40".
pub(crate) fn progress_count(
    label: &'static str,
    label_color: Rgba,
    done: usize,
    total: usize,
) -> Div {
    let t = theme();
    h_flex()
        .justify_between()
        .gap_2()
        .child(div().text_color(label_color).child(label))
        .child(
            mono(h_flex())
                .gap_1()
                .text_xs()
                .child(div().text_color(t.text_primary).child(done.to_string()))
                .child(div().text_color(t.text_faint).child(format!("of {total}"))),
        )
}

/// A ring of `size` pixels for a download: the arc of `fraction` (0 to 1)
/// clockwise from the top over a faint full circle, or, for `None`, a
/// dashed circle (asked for, not started).
pub(crate) fn progress_ring(size: f32, fraction: Option<f32>, color: Rgba) -> impl IntoElement {
    canvas(
        |_, _, _| {},
        move |bounds, _, window, _| {
            let (center, radius) = circle_in(bounds, window);
            match fraction {
                None => {
                    let dashes = [px(1.6), px(2.4)];
                    let mut dashed = PathBuilder::stroke(px(STROKE)).dash_array(&dashes);
                    circle(&mut dashed, center, radius);
                    paint(dashed, color, window);
                }
                Some(fraction) => {
                    let mut track = PathBuilder::stroke(px(STROKE));
                    circle(&mut track, center, radius);
                    paint(
                        track,
                        Rgba {
                            a: color.a * 0.3,
                            ..color
                        },
                        window,
                    );
                    let fraction = fraction.clamp(0.0, 1.0);
                    if fraction > 0.0 {
                        let mut arc = PathBuilder::stroke(px(STROKE));
                        if fraction >= 0.999 {
                            circle(&mut arc, center, radius);
                        } else {
                            let angle = -PI / 2.0 + fraction * 2.0 * PI;
                            arc.move_to(point(center.x, center.y - radius));
                            arc.arc_to(
                                point(radius, radius),
                                px(0.),
                                fraction > 0.5,
                                true,
                                point(
                                    center.x + radius * angle.cos(),
                                    center.y + radius * angle.sin(),
                                ),
                            );
                        }
                        paint(arc, color, window);
                    }
                }
            }
        },
    )
    .size(px(size))
    .flex_none()
}

/// A circle of `size` pixels whose right half is filled: some of a
/// collection's files are here.
pub(crate) fn half_disc(size: f32, color: Rgba) -> impl IntoElement {
    canvas(
        |_, _, _| {},
        move |bounds, _, window, _| {
            let (center, radius) = circle_in(bounds, window);
            let mut outline = PathBuilder::stroke(px(STROKE));
            circle(&mut outline, center, radius);
            paint(outline, color, window);
            let mut half = PathBuilder::fill();
            half.move_to(point(center.x, center.y - radius));
            half.arc_to(
                point(radius, radius),
                px(0.),
                false,
                true,
                point(center.x, center.y + radius),
            );
            half.close();
            paint(half, color, window);
        },
    )
    .size(px(size))
    .flex_none()
}

/// An endless spinner of `size` pixels: a quarter arc turning over a faint
/// circle, for work whose length is unknown. `id` must be unique among its
/// siblings; still under reduced motion.
pub(crate) fn spinner(id: impl Into<ElementId>, size: f32, color: Rgba) -> impl IntoElement {
    div().size(px(size)).flex_none().with_animation(
        id,
        Animation::new(Duration::from_millis(900)).repeat_synced(),
        move |this, turn| {
            this.child(
                canvas(
                    |_, _, _| {},
                    move |bounds, _, window, _| {
                        let (center, radius) = circle_in(bounds, window);
                        let mut track = PathBuilder::stroke(px(STROKE));
                        circle(&mut track, center, radius);
                        paint(
                            track,
                            Rgba {
                                a: color.a * 0.3,
                                ..color
                            },
                            window,
                        );
                        let start = -PI / 2.0 + turn * 2.0 * PI;
                        let end = start + PI / 2.0;
                        let mut arc = PathBuilder::stroke(px(STROKE));
                        arc.move_to(point(
                            center.x + radius * start.cos(),
                            center.y + radius * start.sin(),
                        ));
                        arc.arc_to(
                            point(radius, radius),
                            px(0.),
                            false,
                            true,
                            point(center.x + radius * end.cos(), center.y + radius * end.sin()),
                        );
                        paint(arc, color, window);
                    },
                )
                .size_full(),
            )
        },
    )
}

/// Duration of the download-completed ring-to-check animation.
pub(crate) const COMPLETION_DURATION: Duration = Duration::from_millis(650);

/// A download completing, in 650ms: the full ring of 13 pixels fades and
/// shrinks while a check draws itself, which then takes the colour and size of
/// the resting [`Icon::Check`] of 14 pixels, shown at the end (at once under
/// reduced motion).
pub(crate) fn completion(id: impl Into<ElementId>) -> impl IntoElement {
    h_flex().size(px(14.)).flex_none().with_animation(
        id,
        Animation::new(COMPLETION_DURATION),
        |this, at| {
            if at >= 1. {
                return this.child(icon(Icon::Check, 14., theme().icon_muted));
            }
            this.child(
                canvas(
                    |_, _, _| {},
                    move |bounds, _, window, _| paint_completion(bounds.center(), at, window),
                )
                .size_full(),
            )
        },
    )
}

/// The frame of [`completion`] at `at`, 0 to 1.
fn paint_completion(center: Point<Pixels>, at: f32, window: &mut Window) {
    // How far `at` is from `from` to `to`, 0 to 1, eased out (cubic).
    let phase = |from: f32, to: f32| 1. - (1. - ((at - from) / (to - from)).clamp(0., 1.)).powi(3);
    let t = theme();
    let gone = phase(0., 0.4);
    if gone < 1. {
        let scale = 1. - 0.3 * gone;
        let mut ring = PathBuilder::stroke(px(STROKE * scale));
        circle(&mut ring, center, px((13. / 2. - STROKE) * scale));
        let color = Rgba {
            a: t.accent.a * (1. - gone),
            ..t.accent
        };
        paint(ring, color, window);
    }

    // The shape of `assets/icons/check.svg`, on its 16-unit grid.
    let [start, corner, end] = [(3.6_f32, 8.2_f32), (6.6, 11.2), (12.4, 4.6)];
    let first = (corner.0 - start.0).hypot(corner.1 - start.1);
    let second = (end.0 - corner.0).hypot(end.1 - corner.1);
    let drawn = phase(0.25, 0.7) * (first + second);
    if drawn <= 0. {
        return;
    }
    let settled = phase(0.75, 1.);
    let side = 18. - 4. * settled;
    let place =
        |(x, y): (f32, f32)| center + point(px((x - 8.) * side / 16.), px((y - 8.) * side / 16.));
    let toward = |from: (f32, f32), to: (f32, f32), share: f32| {
        place((
            from.0 + (to.0 - from.0) * share,
            from.1 + (to.1 - from.1) * share,
        ))
    };
    let mut check = PathBuilder::stroke(px(1.2 * side / 16.));
    check.move_to(place(start));
    check.line_to(toward(start, corner, (drawn / first).min(1.)));
    if drawn > first {
        check.line_to(toward(corner, end, (drawn - first) / second));
    }
    let mix = |from: f32, to: f32| from + (to - from) * settled;
    let color = Rgba {
        r: mix(t.accent.r, t.icon_muted.r),
        g: mix(t.accent.g, t.icon_muted.g),
        b: mix(t.accent.b, t.icon_muted.b),
        a: mix(t.accent.a, t.icon_muted.a),
    };
    paint(check, color, window);
}

/// The center and radius of a circle in `bounds`. The center is that of the
/// bounds snapped to device pixels, as gpui snaps an icon's: a glyph centered
/// over the circle stays centered at fractional scale factors, where the
/// bounds start between two device pixels.
fn circle_in(bounds: Bounds<Pixels>, window: &Window) -> (Point<Pixels>, Pixels) {
    let scale = window.scale_factor();
    // gpui's rounding of a positive coordinate: half toward zero.
    let snap = |logical: Pixels| px((f32::from(logical) * scale - 0.5).ceil() / scale);
    let center = point(
        (snap(bounds.left()) + snap(bounds.right())) / 2.0,
        (snap(bounds.top()) + snap(bounds.bottom())) / 2.0,
    );
    let radius = bounds.size.width.min(bounds.size.height) / 2.0 - px(STROKE);
    (center, radius)
}

fn circle(builder: &mut PathBuilder, center: Point<Pixels>, radius: Pixels) {
    let radii = point(radius, radius);
    builder.move_to(point(center.x + radius, center.y));
    builder.arc_to(
        radii,
        px(0.),
        false,
        true,
        point(center.x - radius, center.y),
    );
    builder.arc_to(
        radii,
        px(0.),
        false,
        true,
        point(center.x + radius, center.y),
    );
    builder.close();
}

fn paint(builder: PathBuilder, color: Rgba, window: &mut Window) {
    if let Ok(path) = builder.build() {
        window.paint_path(path, color);
    }
}
