//! The menu of the player bar's output key: this computer or AirPlay
//! speakers, several at once, each with its volume bar.

use std::collections::HashMap;

use gpui::prelude::*;
use gpui::{
    Bounds, Context, MouseButton, MouseDownEvent, Pixels, Point, ScrollEvent, SharedString, Task,
    Window, canvas, div, px, relative, rems,
};
use tape_player::desktop::{Speaker, SpeakerId};

use crate::components::ui::{anchored_menu, h_flex, icon, v_flex};
use crate::icons::Icon;
use crate::root::{Overlay, TapeRoot};
use crate::theme::theme;

const BAR_WIDTH: f32 = 96.;
/// What one notch of the mouse wheel changes.
const WHEEL_STEP: f32 = 0.05;

/// The state of the open menu.
pub(crate) struct OutputMenu {
    pub(crate) position: Point<Pixels>,
    /// The speaker whose volume bar the pointer drags.
    pub(crate) dragging: Option<SpeakerId>,
    /// Where each volume bar was last drawn.
    bars: HashMap<SpeakerId, Bounds<Pixels>>,
    /// Redraws the menu when speakers come and go; ends with the menu.
    _watch: Option<Task<()>>,
}

/// One line of the menu.
#[derive(Debug, PartialEq)]
enum Row {
    Computer {
        checked: bool,
    },
    Section,
    Speaker {
        speaker: Speaker,
        selected: bool,
        available: bool,
    },
    NoneFound,
}

/// The rows for the speakers found and the ones selected. A selected speaker
/// that is gone stays, unavailable.
fn rows(found: &[Speaker], selected: &[Speaker]) -> Vec<Row> {
    let mut rows = vec![
        Row::Computer {
            checked: selected.is_empty(),
        },
        Row::Section,
    ];
    let has = |list: &[Speaker], speaker: &Speaker| list.iter().any(|s| s.id == speaker.id);
    rows.extend(found.iter().map(|speaker| Row::Speaker {
        speaker: speaker.clone(),
        selected: has(selected, speaker),
        available: true,
    }));
    rows.extend(
        selected
            .iter()
            .filter(|speaker| !has(found, speaker))
            .map(|speaker| Row::Speaker {
                speaker: speaker.clone(),
                selected: true,
                available: false,
            }),
    );
    if rows.len() == 2 {
        rows.push(Row::NoneFound);
    }
    rows
}

impl TapeRoot {
    /// Opens the output menu at `position`.
    pub(crate) fn open_output_menu(
        &mut self,
        position: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let watch = self.speakers.as_ref().map(|speakers| {
            let mut found = speakers.subscribe();
            cx.spawn(async move |this, cx| {
                while found.changed().await.is_ok() {
                    if this.update(cx, |_, cx| cx.notify()).is_err() {
                        break;
                    }
                }
            })
        });
        let menu = OutputMenu {
            position,
            dragging: None,
            bars: HashMap::new(),
            _watch: watch,
        };
        self.open_overlay(Overlay::OutputMenu(menu), window, cx);
    }

    pub(crate) fn render_output_menu_overlay(
        &self,
        menu: &OutputMenu,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let t = theme();
        let found = self.speakers.as_ref().map(|s| s.list()).unwrap_or_default();
        let selected = self.outputs.speakers();
        let row = |id: &'static str, index: usize| {
            h_flex()
                .id((id, index))
                .h(px(24.))
                .px(px(6.))
                .gap_3()
                .justify_between()
                .rounded_sm()
                .text_size(rems(13. / 16.))
        };
        let card = v_flex()
            .id("output-menu")
            .min_w(px(220.))
            .p(px(4.))
            .bg(t.bg_surface)
            .border_1()
            .border_color(t.border_modal)
            .rounded_lg()
            .shadow_lg()
            .children(
                rows(&found, &selected)
                    .into_iter()
                    .enumerate()
                    .map(|(index, line)| match line {
                        Row::Computer { checked } => row("output-row", index)
                            .cursor_pointer()
                            .text_color(t.text_primary)
                            .hover(|style| style.bg(theme().ghost_hover))
                            .active(|style| style.bg(theme().ghost_selected))
                            .child("This computer")
                            .when(checked, |this| {
                                this.child(icon(Icon::Check, 12., t.text_primary))
                            })
                            .on_click(cx.listener(|this, _, _, cx| {
                                cx.stop_propagation();
                                this.outputs.use_computer();
                                cx.notify();
                            }))
                            .into_any_element(),
                        Row::Section => v_flex()
                            .child(div().my_1().h(px(1.)).w_full().bg(t.divider))
                            .child(
                                row("output-section", index)
                                    .text_color(t.text_muted)
                                    .child("AirPlay"),
                            )
                            .into_any_element(),
                        Row::NoneFound => row("output-row", index)
                            .text_color(t.text_muted)
                            .child("No AirPlay speakers found")
                            .into_any_element(),
                        Row::Speaker {
                            speaker,
                            selected,
                            available,
                        } => {
                            let name = if available {
                                speaker.name.clone()
                            } else {
                                format!("{} (unavailable)", speaker.name)
                            };
                            let volume = self.outputs.volume(&speaker.id);
                            let id = speaker.id.clone();
                            row("output-row", index)
                                .cursor_pointer()
                                .text_color(if available {
                                    t.text_primary
                                } else {
                                    t.text_muted
                                })
                                .hover(|style| style.bg(theme().ghost_hover))
                                .active(|style| style.bg(theme().ghost_selected))
                                .child(SharedString::from(name))
                                .child(h_flex().gap_2().when(selected, |this| {
                                    this.child(self.render_volume_bar(index, &id, volume, cx))
                                        .child(icon(Icon::Check, 12., t.text_primary))
                                }))
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    cx.stop_propagation();
                                    this.outputs.toggle(speaker.clone());
                                    cx.notify();
                                }))
                                .into_any_element()
                        }
                    }),
            );
        anchored_menu(
            menu.position,
            card,
            cx.listener(|this, _: &MouseDownEvent, window, cx| this.close_overlay(window, cx)),
        )
    }

    /// A thin track whose filled part is the volume; a click, a drag and the
    /// mouse wheel set it.
    fn render_volume_bar(
        &self,
        index: usize,
        id: &SpeakerId,
        volume: f32,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let t = theme();
        let entity = cx.entity();
        let bar_id = id.clone();
        let down_id = id.clone();
        let wheel_id = id.clone();
        h_flex()
            .id(("volume-bar", index))
            .w(px(BAR_WIDTH))
            .h(px(14.))
            .cursor_pointer()
            .child(
                div()
                    .relative()
                    .w_full()
                    .h(px(2.))
                    .bg(t.border_modal)
                    .child(
                        div()
                            .absolute()
                            .top_0()
                            .bottom_0()
                            .left_0()
                            .w(relative(volume.clamp(0.0, 1.0)))
                            .bg(t.accent),
                    ),
            )
            .child(
                canvas(
                    move |bounds, _window, cx| {
                        entity.update(cx, |this, _| {
                            if let Some(menu) = this.output_menu_mut() {
                                menu.bars.insert(bar_id.clone(), bounds);
                            }
                        });
                    },
                    |_bounds, _, _window, _cx| {},
                )
                .absolute()
                .top_0()
                .left_0()
                .right_0()
                .bottom_0(),
            )
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, event: &MouseDownEvent, _, cx| {
                    cx.stop_propagation();
                    if let Some(menu) = this.output_menu_mut() {
                        menu.dragging = Some(down_id.clone());
                    }
                    this.drag_output_volume(event.position);
                    cx.notify();
                }),
            )
            .on_scroll(cx.listener(move |this, event: &ScrollEvent, _, cx| {
                cx.stop_propagation();
                let notches = event.delta.pixel_delta(px(20.)).y / px(20.);
                let volume = this.outputs.volume(&wheel_id) + notches * WHEEL_STEP;
                if notches != 0. {
                    this.outputs.set_volume(&wheel_id, volume);
                    cx.notify();
                }
            }))
            .into_any_element()
    }

    /// Sets the volume of the dragged bar from the pointer.
    pub(crate) fn drag_output_volume(&mut self, position: Point<Pixels>) {
        let Some(menu) = self.output_menu() else {
            return;
        };
        let Some(id) = menu.dragging.clone() else {
            return;
        };
        let Some(bounds) = menu.bars.get(&id).filter(|b| b.size.width > px(0.)) else {
            return;
        };
        let ratio = (position.x - bounds.origin.x) / bounds.size.width;
        self.outputs.set_volume(&id, ratio.clamp(0.0, 1.0));
    }
}

#[cfg(test)]
mod tests;
