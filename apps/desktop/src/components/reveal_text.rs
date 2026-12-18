//! A line of text cut with "…" when it is too long for its box. Hovered,
//! a cut line shows whole over what follows it, on a plate of the page's
//! background that fades out, as a cell of the track list does.

use gpui::{
    App, AvailableSpace, Bounds, DispatchPhase, IntoElement, MouseMoveEvent, Pixels, Rgba,
    SharedString, Styled, Window, canvas, fill, linear_color_stop, linear_gradient, point, px,
    size,
};

use crate::components::track_row::{paint_line, paint_truncated_line, shape};

/// Room between the whole line and the fade.
const REVEAL_GAP: Pixels = px(8.);
const REVEAL_FADE: Pixels = px(24.);

/// `text` in `font_size` and `color`, `height` high, at the right of its
/// box when `align_right` and it fits; `background` is behind the box.
pub(crate) fn reveal_text(
    text: SharedString,
    font_size: Pixels,
    height: Pixels,
    color: Rgba,
    background: Rgba,
    align_right: bool,
) -> impl IntoElement {
    canvas(
        move |bounds, window, cx: &mut App| {
            let mut style = window.text_style();
            style.font_size = font_size.into();
            let line = shape(&text, &style, window);
            let ellipsis = shape("…", &style, window);
            // Under the pointer and seen (a scrolled area clips it).
            let visible = bounds.intersect(&window.content_mask().bounds);
            let hovered = |window: &Window| visible.contains(&window.mouse_position());
            if line.width > bounds.size.width
                && hovered(window)
                && !window.last_input_was_touch()
                && !cx.has_active_drag()
            {
                let solid = line.width + REVEAL_GAP;
                let whole = line.clone();
                let mut plate = canvas(
                    |_, _, _| {},
                    move |plate: Bounds<Pixels>, (), window: &mut Window, _| {
                        let solid = Bounds::new(plate.origin, size(solid, height));
                        let fade = Bounds::new(
                            point(solid.right(), solid.top()),
                            size(REVEAL_FADE, height),
                        );
                        window.paint_quad(fill(solid, background));
                        window.paint_quad(fill(
                            fade,
                            linear_gradient(
                                90.,
                                linear_color_stop(background, 0.),
                                linear_color_stop(
                                    Rgba {
                                        a: 0.,
                                        ..background
                                    },
                                    1.,
                                ),
                            ),
                        ));
                        window.paint_layer(|window| {
                            paint_line(&whole, solid.origin, height, color.into(), None, window);
                        });
                    },
                )
                .w(solid + REVEAL_FADE)
                .h(height)
                .into_any_element();
                plate.layout_as_root(AvailableSpace::min_size(), window, cx);
                let mask = window.content_mask();
                window.defer_draw(plate, bounds.origin, 1, Some(mask));
            }
            (line, ellipsis, visible)
        },
        move |bounds, (line, ellipsis, visible), window, _| {
            let origin = if align_right && line.width <= bounds.size.width {
                bounds.origin + point(bounds.size.width - line.width, px(0.))
            } else {
                bounds.origin
            };
            paint_truncated_line(
                &line,
                Bounds::new(origin, bounds.size),
                color.into(),
                &ellipsis,
                window,
            );
            // Draw the view again when the pointer comes or goes, for the
            // whole line: a cached view keeps its drawing otherwise.
            let hovered = visible.contains(&window.mouse_position());
            let view = window.current_view();
            window.on_mouse_event(move |event: &MouseMoveEvent, phase, _, cx| {
                if phase == DispatchPhase::Bubble && visible.contains(&event.position) != hovered {
                    cx.notify(view);
                }
            });
        },
    )
    .w_full()
    .h(height)
}
