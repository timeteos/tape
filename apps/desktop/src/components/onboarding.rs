//! The full-window screens of a device that joined a library, shown while
//! its first sync goes on: the theme, how Tape works, then the wait until
//! the library opens (`OnboardingCommand::Finish` tells the app the user is
//! done with the screens).
//! Headings, explanations and sync feedback can be selected.

use gpui::prelude::*;
use gpui::{AnyElement, Context, FontWeight, div, px};

use tape_app::{JoiningViewModel, OnboardingCommand, TapeMode, ThemeChoice};

use super::progress_ring::{progress_ring, spinner};
use crate::components::selectable_text::selectable_text;
use crate::components::ui::{chip, h_flex, primary_button, v_flex};
use crate::root::TapeRoot;
use crate::theme::theme;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum OnboardingStep {
    #[default]
    Theme,
    HowTapeWorks,
    /// Done with the screens: waiting for the library.
    Waiting,
}

/// A bold lead and what it says.
const HOW_TAPE_WORKS: [(&str, &str); 3] = [
    (
        "One library, on all your devices.",
        "Tags, edits and new music you add reach your other devices on their own, whenever \
         they are on the same network. Nothing goes through the internet: your devices talk \
         to each other directly.",
    ),
    (
        "Music stays where it is until you want it.",
        "The whole library shows on every device, but a track plays only once it is \
         downloaded here. Download an album or a track to keep it on this device; covers \
         come on their own.",
    ),
    (
        "Let tags do the downloading.",
        "In Settings, pick tags to keep on this device: their tracks download automatically, \
         now and when new ones are tagged.",
    ),
];

impl TapeRoot {
    /// Whether the onboarding flow takes the window: a library was joined
    /// and is syncing.
    pub(crate) fn shows_onboarding_flow(&self) -> bool {
        self.app_mode == TapeMode::Onboarding
            && matches!(
                self.joining,
                JoiningViewModel::Syncing { .. }
                    | JoiningViewModel::Synced
                    | JoiningViewModel::Opening
            )
    }

    /// `error`: what failed last (the sync is retried).
    pub(crate) fn render_onboarding_flow(
        &self,
        error: Option<String>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let t = theme();
        let body = match self.onboarding_step {
            OnboardingStep::Theme => self.theme_step(cx),
            OnboardingStep::HowTapeWorks => self.how_tape_works_step(cx),
            OnboardingStep::Waiting => self.waiting_step(error),
        };
        h_flex()
            .flex_1()
            .justify_center()
            .items_center()
            .child(
                v_flex()
                    .w(px(520.))
                    .px(px(24.))
                    .py(px(24.))
                    .bg(t.bg_surface)
                    .border_1()
                    .border_color(t.border)
                    .rounded_xl()
                    .gap_4()
                    .children(body),
            )
            .into_any_element()
    }

    fn theme_step(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let choices = [
            ("Dark", ThemeChoice::Dark),
            ("Light", ThemeChoice::Light),
            ("System", ThemeChoice::System),
        ];
        vec![
            title("Choose a theme"),
            h_flex()
                .gap_2()
                .children(choices.map(|(label, choice)| {
                    chip(
                        label,
                        label,
                        self.settings.theme == choice,
                        Box::new(cx.listener(move |this, _, _, _| {
                            this.update_settings(tape_app::DeviceSettingsChange::SetTheme(choice));
                        })),
                    )
                }))
                .into_any_element(),
            next_button(
                "onboarding-next",
                "Next",
                cx.listener(|this, _, _, cx| {
                    this.onboarding_step = OnboardingStep::HowTapeWorks;
                    cx.notify();
                }),
            ),
        ]
    }

    fn how_tape_works_step(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let t = theme();
        let mut children = vec![title("How Tape works")];
        children.extend(
            HOW_TAPE_WORKS
                .into_iter()
                .enumerate()
                .map(|(i, (lead, text))| {
                    v_flex()
                        .gap_1()
                        .child(
                            div()
                                .font_weight(FontWeight::SEMIBOLD)
                                .child(selectable_text(("how-tape-works-lead", i), lead)),
                        )
                        .child(
                            div()
                                .text_color(t.text_muted)
                                .child(selectable_text(("how-tape-works-text", i), text)),
                        )
                        .into_any_element()
                }),
        );
        children.push(next_button(
            "onboarding-start-listening",
            "Start listening",
            cx.listener(|this, _, _, cx| {
                this.dispatch_onboarding(OnboardingCommand::Finish);
                this.onboarding_step = OnboardingStep::Waiting;
                cx.notify();
            }),
        ));
        children
    }

    fn waiting_step(&self, error: Option<String>) -> Vec<AnyElement> {
        let t = theme();
        let (progress, detail) = match self.joining {
            JoiningViewModel::Syncing {
                received,
                to_receive,
            } if to_receive > 0 => (
                Some(received as f32 / to_receive as f32),
                format!("{received} of {to_receive} changes received"),
            ),
            JoiningViewModel::Opening => (None, "Opening your library…".to_owned()),
            _ => (None, String::new()),
        };
        let ring = match progress {
            Some(fraction) => progress_ring(28., Some(fraction), t.accent).into_any_element(),
            None => spinner("onboarding-waiting", 28., t.accent).into_any_element(),
        };
        let mut children = vec![
            h_flex()
                .gap_3()
                .child(ring)
                .child(title("Getting your library ready…"))
                .into_any_element(),
        ];
        if !detail.is_empty() {
            children.push(
                div()
                    .text_color(t.text_muted)
                    .child(selectable_text("onboarding-detail", detail))
                    .into_any_element(),
            );
        }
        if let Some(error) = error {
            children.push(
                div()
                    .text_sm()
                    .text_color(t.text_error)
                    .child(selectable_text("onboarding-error", error))
                    .into_any_element(),
            );
        }
        children
    }
}

fn title(text: &'static str) -> AnyElement {
    div()
        .text_2xl()
        .font_weight(FontWeight::SEMIBOLD)
        .child(selectable_text(text, text))
        .into_any_element()
}

fn next_button(
    id: &'static str,
    label: &'static str,
    on_click: impl Fn(&gpui::ClickEvent, &mut gpui::Window, &mut gpui::App) + 'static,
) -> AnyElement {
    h_flex()
        .justify_end()
        .child(primary_button(id, label, Some(Box::new(on_click))))
        .into_any_element()
}
