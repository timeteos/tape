//! One picker for the player controlled by Tape and this computer's audio output.
//! Selecting a player never reroutes audio.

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

#[derive(Clone, PartialEq, Eq, Hash)]
pub(crate) enum VolumeTarget {
    Local(SpeakerId),
    Remote {
        device: String,
        session: String,
        output: String,
    },
}

/// The state of the open menu.
pub(crate) struct OutputMenu {
    pub(crate) position: Point<Pixels>,
    /// The speaker whose volume bar the pointer drags.
    pub(crate) dragging: Option<VolumeTarget>,
    preview: Option<u8>,
    /// Where each volume bar was last drawn.
    bars: HashMap<VolumeTarget, Bounds<Pixels>>,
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

/// Keep a lost selection visible for reconnection. This is the single
/// eligibility check for the idle button and the menu.
fn offered(device: &tape_app::DeviceViewModel, selected: Option<&str>) -> bool {
    !device.this_device && (device.sync.can_provide_files() || selected == Some(device.id.as_str()))
}

impl TapeRoot {
    pub(crate) fn has_player_choices(&self) -> bool {
        self.remote.device.is_some()
            || self
                .library_info_view
                .devices
                .iter()
                .any(|d| offered(d, None))
    }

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
            preview: None,
            bars: HashMap::new(),
            _watch: watch,
        };
        self.open_overlay(Overlay::OutputMenu(menu), window, cx);
        self.dispatch(tape_app::AppCommand::PlayerPicker(true));
    }

    fn render_player_choices(&self, menu: &OutputMenu, cx: &mut Context<Self>) -> gpui::Div {
        let t = theme();
        let devices = &self.library_info_view.devices;
        let peers = devices
            .iter()
            .filter(|d| offered(d, self.remote.device.as_deref()));
        let mut players = v_flex().flex_none().gap_1();
        let mut volume_index = 0;
        players = players.child(
            div()
                .px_2()
                .py_1()
                .text_xs()
                .text_color(t.text_muted)
                .child("Choose player"),
        );
        for (index, d) in devices
            .iter()
            .filter(|d| d.this_device)
            .chain(peers)
            .enumerate()
        {
            let device = (!d.this_device).then(|| d.id.clone());
            let active = device == self.remote.device;
            let reconnect = active && !d.this_device && !self.remote.connected;
            let summary = self.remote.summaries.get(&d.id);
            let name = if d.this_device {
                "This computer".to_owned()
            } else {
                d.name.clone()
            };
            let detail = match summary {
                _ if reconnect => "Disconnected · Click to reconnect".to_owned(),
                None if self.remote.summaries.is_empty() => "Connecting…".to_owned(),
                None => "Unavailable".to_owned(),
                Some(s) if s.title.is_empty() => "Idle".to_owned(),
                Some(s) if s.artist.is_empty() => s.title.clone(),
                Some(s) => format!("{} · {}", s.title, s.artist),
            };
            let mut line = h_flex().gap_1().child(
                h_flex()
                    .id(("choose-player", index))
                    .flex_1()
                    .min_w_0()
                    .gap_2()
                    .px_2()
                    .py_1()
                    .rounded_md()
                    .cursor_pointer()
                    .hover(|s| s.bg(theme().ghost_hover))
                    .child(
                        div()
                            .w(px(14.))
                            .when(active, |v| v.child(icon(Icon::Check, 13., t.accent))),
                    )
                    .child(
                        v_flex()
                            .min_w_0()
                            .flex_1()
                            .child(
                                div()
                                    .truncate()
                                    .text_sm()
                                    .text_color(if active { t.accent } else { t.text_primary })
                                    .child(name),
                            )
                            .child(
                                div()
                                    .truncate()
                                    .text_xs()
                                    .text_color(t.text_muted)
                                    .child(detail),
                            ),
                    )
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.close_overlay(window, cx);
                        if !active || reconnect {
                            this.dispatch(tape_app::AppCommand::SelectPlayer(device.clone()));
                        }
                    })),
            );
            if let Some(s) = summary.filter(|s| !reconnect && !s.title.is_empty()) {
                let id = d.id.clone();
                let play = !s.playing;
                line = line.child(
                    h_flex()
                        .id(("quick-play", index))
                        .size(px(30.))
                        .justify_center()
                        .rounded_md()
                        .cursor_pointer()
                        .hover(|v| v.bg(theme().ghost_hover))
                        .child(icon(
                            if play {
                                Icon::PlayerPlay
                            } else {
                                Icon::PlayerPause
                            },
                            15.,
                            t.text_primary,
                        ))
                        .on_click(cx.listener(move |this, _, _, _| {
                            this.dispatch(tape_app::AppCommand::QuickPlayback {
                                device: id.clone(),
                                play,
                            });
                        })),
                );
            }
            players = players.child(line);
            if let Some(s) = summary.filter(|_| !reconnect && !d.this_device) {
                for output in &s.outputs {
                    let target = VolumeTarget::Remote {
                        device: d.id.clone(),
                        session: s.session.clone(),
                        output: output.id.clone(),
                    };
                    let preview = menu
                        .preview
                        .filter(|_| menu.dragging.as_ref() == Some(&target));
                    let level = preview.unwrap_or(output.percent);
                    let label = if output.muted && preview.is_none() {
                        "Muted".to_owned()
                    } else {
                        format!("{level}%")
                    };
                    players = players.child(
                        h_flex()
                            .pl(px(30.))
                            .pr_2()
                            .gap_2()
                            .text_xs()
                            .text_color(t.text_muted)
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .truncate()
                                    .child(output.name.clone()),
                            )
                            .child(self.render_volume_bar(
                                ("remote-volume", volume_index),
                                target,
                                level as f32 / 100.,
                                cx,
                            ))
                            .child(div().w(px(42.)).text_right().child(label)),
                    );
                    volume_index += 1;
                }
            }
        }
        players = players.child(div().my_1().h(px(1.)).bg(t.divider)).child(
            div()
                .px_2()
                .py_1()
                .text_xs()
                .text_color(t.text_muted)
                .child("Audio output on this computer"),
        );
        players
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
                .flex_none()
                .h(px(26.))
                .px(px(6.))
                .gap_3()
                .justify_between()
                .rounded_sm()
                .text_size(rems(13. / 16.))
        };
        let card = v_flex()
            .id("output-menu")
            .w(px(320.))
            .max_h(px(420.))
            .overflow_y_scroll()
            .p(px(4.))
            .bg(t.bg_surface)
            .border_1()
            .border_color(t.border_modal)
            .rounded_lg()
            .shadow_lg()
            .when(self.has_player_choices(), |card| {
                card.child(self.render_player_choices(menu, cx))
            })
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
                            .child(if self.has_player_choices() {
                                "System output"
                            } else {
                                "This computer"
                            })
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
                                    this.child(self.render_volume_bar(
                                        ("volume-bar", index),
                                        VolumeTarget::Local(id),
                                        volume,
                                        cx,
                                    ))
                                    .child(icon(
                                        Icon::Check,
                                        12.,
                                        t.text_primary,
                                    ))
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

    /// Local AirPlay adjusts continuously. A remote drag sends one
    /// absolute value on release, bound to the peer, session and output.
    fn render_volume_bar(
        &self,
        key: (&'static str, usize),
        id: VolumeTarget,
        volume: f32,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let t = theme();
        let entity = cx.entity();
        let bar_id = id.clone();
        let down_id = id.clone();
        let wheel_id = id.clone();
        h_flex()
            .id(key)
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
                let VolumeTarget::Local(wheel_id) = &wheel_id else {
                    return;
                };
                cx.stop_propagation();
                let notches = event.delta.pixel_delta(px(20.)).y / px(20.);
                let volume = this.outputs.volume(wheel_id) + notches * WHEEL_STEP;
                if notches != 0. {
                    this.outputs.set_volume(wheel_id, volume);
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
        let ratio = ratio.clamp(0.0, 1.0);
        match id {
            VolumeTarget::Local(id) => self.outputs.set_volume(&id, ratio),
            VolumeTarget::Remote { .. } => {
                if let Some(menu) = self.output_menu_mut() {
                    menu.preview = Some((ratio * 100.).round() as u8);
                }
            }
        }
    }

    pub(crate) fn finish_output_volume(&mut self) {
        let Some(menu) = self.output_menu_mut() else {
            return;
        };
        if let (
            Some(VolumeTarget::Remote {
                device,
                session,
                output,
            }),
            Some(percent),
        ) = (menu.dragging.take(), menu.preview.take())
        {
            self.dispatch(tape_app::AppCommand::SetRemoteVolume {
                device,
                session,
                output,
                percent,
            });
        }
    }
}

#[cfg(test)]
mod tests;
