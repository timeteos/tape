//! Bulk lookup dialog for artists without photos.

use gpui::prelude::*;
use gpui::{AnyElement, ClickEvent, Context, Task, Window, div, px};
use tape_app::{ARTIST_IMAGE_SOURCES, ArtistImageFillEvent, ArtistImageFillSummary};

use crate::components::progress::spinner;
use crate::components::ui::{
    OnClick, card, dialog_footer, dialog_header, h_flex, modal_layer, primary_button,
    secondary_button, v_flex, warning_note,
};
use crate::helpers::list_and;
use crate::root::{Overlay, TapeRoot};
use crate::theme::theme;

pub(crate) struct ArtistImageFill {
    id: u64,
    pub(crate) from_care: bool,
    state: ArtistImageFillState,
    task: Option<Task<()>>,
}

enum ArtistImageFillState {
    Confirm,
    Starting,
    Running {
        done: usize,
        total: usize,
        artist_name: String,
        updated: usize,
        not_found: usize,
        failed: usize,
    },
    Done(ArtistImageFillSummary),
    Failed(String),
}

impl TapeRoot {
    pub(crate) fn open_artist_image_fill(
        &mut self,
        from_care: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let id = self.last_request + 1;
        self.open_overlay(
            Overlay::ArtistImageFill(ArtistImageFill {
                id,
                from_care,
                state: ArtistImageFillState::Confirm,
                task: None,
            }),
            window,
            cx,
        );
    }

    fn start_artist_image_fill(&mut self, cx: &mut Context<Self>) {
        let Some(fill) = self.artist_image_fill_mut() else {
            return;
        };
        let id = fill.id;
        fill.state = ArtistImageFillState::Starting;
        let app = self.app_shell.clone();
        let task = cx.spawn(async move |this, cx| {
            let mut events = match app.fill_missing_artist_images() {
                Ok(events) => events,
                Err(error) => {
                    let _ = this.update(cx, |this, cx| {
                        if let Some(fill) = this.artist_image_fill_mut().filter(|f| f.id == id) {
                            fill.state = ArtistImageFillState::Failed(error.to_string());
                            fill.task = None;
                            cx.notify();
                        }
                    });
                    return;
                }
            };
            while let Some(event) = events.recv().await {
                let keep_going = this
                    .update(cx, |this, cx| {
                        let Some(fill) = this.artist_image_fill_mut().filter(|f| f.id == id) else {
                            return false;
                        };
                        match event {
                            Ok(ArtistImageFillEvent::Started { total }) => {
                                fill.state = ArtistImageFillState::Running {
                                    done: 0,
                                    total,
                                    artist_name: String::new(),
                                    updated: 0,
                                    not_found: 0,
                                    failed: 0,
                                };
                            }
                            Ok(ArtistImageFillEvent::Progress {
                                done,
                                total,
                                artist_name,
                                updated,
                                not_found,
                                failed,
                            }) => {
                                fill.state = ArtistImageFillState::Running {
                                    done,
                                    total,
                                    artist_name,
                                    updated,
                                    not_found,
                                    failed,
                                };
                            }
                            Ok(ArtistImageFillEvent::Done(summary)) => {
                                fill.state = ArtistImageFillState::Done(summary);
                                fill.task = None;
                            }
                            Err(error) => {
                                fill.state = ArtistImageFillState::Failed(error.to_string());
                                fill.task = None;
                            }
                        }
                        cx.notify();
                        true
                    })
                    .unwrap_or(false);
                if !keep_going {
                    break;
                }
            }
        });
        if let Some(fill) = self.artist_image_fill_mut().filter(|f| f.id == id) {
            fill.task = Some(task);
        }
        cx.notify();
    }

    pub(crate) fn render_artist_image_fill(
        &self,
        fill: &ArtistImageFill,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let t = theme();
        let close = || -> OnClick {
            Box::new(cx.listener(|this, _: &ClickEvent, window, cx| {
                this.close_overlay(window, cx);
            }))
        };
        let running = matches!(
            fill.state,
            ArtistImageFillState::Starting | ArtistImageFillState::Running { .. }
        );

        let body = match &fill.state {
            ArtistImageFillState::Confirm => v_flex()
                .gap_2()
                .child(
                    div()
                        .text_sm()
                        .text_color(t.text_primary)
                        .child(format!(
                            "Fetch the first matching photo from {} for every artist without a photo.",
                            list_and(ARTIST_IMAGE_SOURCES.iter().map(|s| s.name()))
                        )),
                )
                .child(
                    div()
                        .text_xs()
                        .text_color(t.text_muted)
                        .child(format!(
                            "Existing artist photos and custom view photos are kept untouched. Artist names are sent to {}.",
                            list_and(ARTIST_IMAGE_SOURCES.iter().map(|s| s.name()))
                        )),
                )
                .into_any_element(),
            ArtistImageFillState::Starting => h_flex()
                .gap_2()
                .py_3()
                .child(spinner("artist-fill-spinner", 16., t.accent))
                .child(
                    div()
                        .text_sm()
                        .text_color(t.text_secondary)
                        .child("Finding artists without photos…"),
                )
                .into_any_element(),
            ArtistImageFillState::Running {
                done,
                total,
                artist_name,
                updated,
                not_found,
                failed,
            } => {
                let ratio = if *total == 0 {
                    1.0
                } else {
                    (*done as f32 / *total as f32).clamp(0.0, 1.0)
                };
                v_flex()
                    .gap_3()
                    .child(
                        h_flex()
                            .gap_2()
                            .child(spinner("artist-fill-running-spinner", 16., t.accent))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .truncate()
                                    .text_sm()
                                    .text_color(t.text_primary)
                                    .child(if artist_name.is_empty() {
                                        format!("0 of {total} artists")
                                    } else {
                                        format!("{done} of {total} · {artist_name}")
                                    }),
                            ),
                    )
                    .child(
                        div()
                            .w_full()
                            .h(px(6.))
                            .rounded_full()
                            .bg(t.bg_muted)
                            .overflow_hidden()
                            .child(div().h_full().w(gpui::relative(ratio)).bg(t.accent)),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(t.text_muted)
                            .child(format!(
                                "{updated} added · {not_found} not found · {failed} failed"
                            )),
                    )
                    .into_any_element()
            }
            ArtistImageFillState::Done(summary) => {
                let message = if summary.total == 0 {
                    "Every artist already has a photo.".to_owned()
                } else {
                    format!(
                        "Checked {} artists: {} added, {} not found, {} failed.",
                        summary.total, summary.updated, summary.not_found, summary.failed
                    )
                };
                div()
                    .py_2()
                    .text_sm()
                    .text_color(t.text_primary)
                    .child(message)
                    .into_any_element()
            }
            ArtistImageFillState::Failed(error) => warning_note(error.clone()),
        };

        let actions: Vec<AnyElement> = match &fill.state {
            ArtistImageFillState::Confirm => vec![
                secondary_button("artist-fill-cancel", "Cancel", Some(close())),
                primary_button(
                    "artist-fill-start",
                    "Fill photos",
                    Some(Box::new(cx.listener(|this, _: &ClickEvent, _, cx| {
                        this.start_artist_image_fill(cx);
                    }))),
                ),
            ],
            ArtistImageFillState::Starting | ArtistImageFillState::Running { .. } => {
                vec![secondary_button("artist-fill-stop", "Stop", Some(close()))]
            }
            ArtistImageFillState::Done(_) => {
                vec![primary_button("artist-fill-done", "Done", Some(close()))]
            }
            ArtistImageFillState::Failed(_) => vec![
                secondary_button("artist-fill-close", "Close", Some(close())),
                primary_button(
                    "artist-fill-retry",
                    "Try again",
                    Some(Box::new(cx.listener(|this, _: &ClickEvent, _, cx| {
                        this.start_artist_image_fill(cx);
                    }))),
                ),
            ],
        };

        let modal = card(480.).child(
            v_flex()
                .gap_4()
                .child(dialog_header(
                    "Fill artist photos",
                    Some("Automatic lookup from Deezer and MusicBrainz"),
                    (!running).then(close),
                ))
                .child(body)
                .child(dialog_footer(None, actions)),
        );

        modal_layer("artist-fill-backdrop", modal, (!running).then(close))
    }
}
