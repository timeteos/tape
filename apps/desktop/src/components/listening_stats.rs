//! Whole-library listening statistics, drawn with GPUI divs.
use crate::{components::tooltip::Tooltip, root::TapeRoot, theme::theme};
use gpui::{Context, SharedString, div, prelude::*, px, relative};
use tape_app::{AppCommand, CatalogCommand, StatsPeriod};

fn duration(seconds: i64) -> String {
    if seconds >= 3600 {
        format!("{} h {:02} min", seconds / 3600, seconds / 60 % 60)
    } else if seconds >= 60 {
        format!("{} min", seconds / 60)
    } else {
        format!("{seconds} s")
    }
}
fn card(title: &str) -> gpui::Div {
    div()
        .flex_1()
        .min_w_0()
        .p_2()
        .bg(theme().bg_base)
        .border_1()
        .border_color(theme().border_modal)
        .rounded_md()
        .flex()
        .flex_col()
        .gap_2()
        .child(div().text_size(px(12.)).child(title.to_owned()))
}
fn ranked(title: &str, entries: &[tape_app::StatsEntry], time: bool) -> gpui::Div {
    let max = entries.first().map_or(1, |e| e.value.max(1));
    card(title).children(entries.iter().map(|e| {
        div()
            .flex()
            .flex_col()
            .gap_1()
            .child(
                div()
                    .flex()
                    .justify_between()
                    .gap_1()
                    .child(div().flex_1().min_w_0().truncate().child(e.name.clone()))
                    .child(if time {
                        duration(e.value)
                    } else {
                        e.value.to_string()
                    }),
            )
            .when(!e.detail.is_empty(), |d| {
                d.child(
                    div()
                        .truncate()
                        .text_color(theme().text_muted)
                        .child(e.detail.clone()),
                )
            })
            .child(
                div().h(px(3.)).bg(theme().bg_input).child(
                    div()
                        .h_full()
                        .w(relative(e.value as f32 / max as f32))
                        .bg(theme().accent),
                ),
            )
    }))
}

impl TapeRoot {
    pub(crate) fn request_listening_stats(&mut self, period: StatsPeriod, back: u32) {
        self.stats_period = period;
        self.dispatch(AppCommand::Catalog(CatalogCommand::ShowListeningStats {
            period,
            back,
        }));
    }
    pub(crate) fn render_listening_stats(&self, cx: &mut Context<Self>) -> gpui::AnyElement {
        let view = &self.listening_stats_view;
        let stats = &view.totals;
        let mut controls = div().flex().flex_wrap().items_center().gap_1();
        for (period, label) in [
            (StatsPeriod::Week, "Week"),
            (StatsPeriod::Month, "Month"),
            (StatsPeriod::Year, "Year"),
            (StatsPeriod::AllTime, "All time"),
        ] {
            controls = controls.child(Self::header_button(
                label,
                label,
                self.stats_period == period,
                cx.listener(move |this, _, _, cx| {
                    this.request_listening_stats(period, 0);
                    cx.notify();
                }),
            ));
        }
        let period = view.period;
        let back = view.back;
        if period != StatsPeriod::AllTime {
            controls = controls.child(Self::header_button(
                "stats-back",
                "‹",
                false,
                cx.listener(move |this, _, _, cx| {
                    this.request_listening_stats(period, back.saturating_add(1));
                    cx.notify();
                }),
            ));
        }
        controls = controls.child(
            div()
                .text_color(theme().text_muted)
                .child(view.title.clone()),
        );
        if period != StatsPeriod::AllTime {
            controls = controls.child(
                div()
                    .id("stats-forward")
                    .when(!view.can_go_forward, |d| d.opacity(0.3))
                    .child(Self::header_button(
                        "stats-next",
                        "›",
                        false,
                        cx.listener(move |this, _, _, cx| {
                            if back > 0 {
                                this.request_listening_stats(period, back - 1);
                                cx.notify();
                            }
                        }),
                    )),
            );
        }
        let mut pane = div()
            .flex()
            .flex_col()
            .gap_3()
            .text_size(px(11.))
            .text_color(theme().text_primary)
            .child(controls);
        if stats.seconds == 0 && stats.listens == 0 {
            return pane
                .child("No listening in this period.")
                .into_any_element();
        }
        let comparison = view
            .previous_seconds
            .filter(|s| *s > 0)
            .map(|s| {
                format!(
                    "{:+.0}% vs {}",
                    (stats.seconds as f64 / s as f64 - 1.) * 100.,
                    view.previous_label
                )
            })
            .unwrap_or_default();
        let days = view
            .days_in_period
            .map_or(stats.days.to_string(), |n| format!("{} / {n}", stats.days));
        let percent = if stats.library_tracks > 0 {
            stats.tracks * 100 / stats.library_tracks
        } else {
            0
        };
        pane = pane.child(
            div().flex().gap_2().children(
                [
                    ("Listening time", duration(stats.seconds), comparison),
                    ("Listens", stats.listens.to_string(), String::new()),
                    (
                        "Tracks played",
                        stats.tracks.to_string(),
                        format!("{percent}% of the library"),
                    ),
                    ("Days with music", days, String::new()),
                ]
                .into_iter()
                .map(|(label, value, detail)| {
                    card(label)
                        .child(div().text_size(px(18.)).child(value))
                        .child(div().text_color(theme().text_muted).child(detail))
                }),
            ),
        );
        let max = stats
            .buckets
            .iter()
            .map(|b| b.value)
            .max()
            .unwrap_or(1)
            .max(1);
        let mut bars = div().h(px(110.)).flex().items_end().gap(px(2.));
        let every = stats.buckets.len().div_ceil(8).max(1);
        for (i, bucket) in stats.buckets.iter().enumerate() {
            bars = bars.child(
                div()
                    .id(("stats-bucket", i))
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .flex()
                    .flex_col()
                    .justify_end()
                    .tooltip(Tooltip::builder(
                        bucket.name.clone().into(),
                        vec![duration(bucket.value).into()],
                    ))
                    .child(
                        div()
                            .h(px(85. * bucket.value as f32 / max as f32))
                            .bg(theme().accent),
                    )
                    .child(div().h(px(18.)).truncate().text_size(px(9.)).child(
                        if i % every == 0 {
                            bucket.detail.clone()
                        } else {
                            String::new()
                        },
                    )),
            );
        }
        pane = pane
            .child(
                card(
                    if matches!(period, StatsPeriod::Week | StatsPeriod::Month) {
                        "Listening time per day"
                    } else {
                        "Listening time per month"
                    },
                )
                .child(
                    div()
                        .text_color(theme().text_muted)
                        .child(format!("Peak {}", duration(max))),
                )
                .child(bars),
            )
            .child(
                div()
                    .flex()
                    .gap_2()
                    .child(ranked("Top artists", &stats.artists, false))
                    .child(ranked("Top albums", &stats.albums, false))
                    .child(ranked("Top tracks", &stats.top_tracks, false)),
            );
        let max = stats.hours.iter().copied().max().unwrap_or(1).max(1);
        let mut heat = card("When you listen");
        for (day, label) in ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"]
            .into_iter()
            .enumerate()
        {
            let mut row = div()
                .flex()
                .items_center()
                .gap(px(2.))
                .child(div().w(px(26.)).child(label));
            for hour in 0..24 {
                let value = stats.hours.get(day * 24 + hour).copied().unwrap_or(0);
                row = row.child(
                    div()
                        .id(SharedString::from(format!("stats-hour-{day}-{hour}")))
                        .flex_1()
                        .h(px(11.))
                        .rounded_sm()
                        .bg(theme()
                            .accent
                            .opacity(0.06 + 0.94 * value as f32 / max as f32))
                        .tooltip(Tooltip::builder(
                            format!("{label} {hour}:00–{}:00", hour + 1).into(),
                            vec![duration(value).into()],
                        )),
                );
            }
            heat = heat.child(row);
        }
        heat = heat.child(
            div()
                .flex()
                .justify_between()
                .pl(px(28.))
                .children(["0h", "6h", "12h", "18h", "24h"].map(|s| div().child(s))),
        );
        pane.child(heat)
            .child(ranked("On which device", &stats.devices, true))
            .into_any_element()
    }
}
