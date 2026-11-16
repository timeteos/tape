use gpui::prelude::*;
use gpui::{AnyView, App, Context, SharedString, Window, div, px};

use crate::theme::theme;

/// A small hover tooltip: a title and, under it, one muted line per entry.
pub(crate) struct Tooltip {
    title: SharedString,
    lines: Vec<SharedString>,
}

impl Tooltip {
    /// A builder for `.tooltip(...)`. The strings are built once by the
    /// caller; the view only exists while the tooltip is shown.
    pub(crate) fn builder(
        title: SharedString,
        lines: Vec<SharedString>,
    ) -> impl Fn(&mut Window, &mut App) -> AnyView + 'static {
        move |_, cx| {
            let title = title.clone();
            let lines = lines.clone();
            cx.new(|_| Self { title, lines }).into()
        }
    }
}

impl Render for Tooltip {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let t = theme();
        // The outer padding keeps the tooltip off the cursor.
        // Laid out outside the window's root element: name the font here.
        div()
            .font_family(crate::assets::FONT_FAMILY)
            .pl_2()
            .pt(px(10.))
            .child(
                div()
                    .px_2()
                    .py_1()
                    .flex()
                    .flex_col()
                    .bg(t.bg_surface)
                    .border_1()
                    .border_color(t.border_modal)
                    .rounded_sm()
                    .shadow_lg()
                    .text_size(px(12.))
                    .child(div().text_color(t.text_primary).child(self.title.clone()))
                    .children(
                        self.lines
                            .iter()
                            .map(|line| div().text_color(t.text_muted).child(line.clone())),
                    ),
            )
    }
}
