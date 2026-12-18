//! Settings' Listening page: what the whole library was listened to in the
//! last 7, 30 or 365 days, or ever, laid out like a plotting report: what a
//! listen is, the key figures, the listening time over the range as an
//! area, then the rankings as horizontal bars over light gridlines. The
//! range's listens export as CSV. Figures can be selected.

use std::path::PathBuf;

use crate::{
    components::{
        reveal_text::reveal_text,
        selectable_text::selectable_text,
        sidebar_modal::page_title,
        tooltip::Tooltip,
        ui::{OnClick, h_flex, icon, secondary_button, v_flex},
    },
    icons::Icon,
    root::{Surface, TapeRoot},
    theme::theme,
};
use gpui::{
    Bounds, Context, FontWeight, PathBuilder, Pixels, Point, SharedString, div, point, prelude::*,
    px, relative, rems,
};
use tape_app::{AppCommand, CatalogCommand, StatsBucketing, StatsEntry, StatsRange};

/// What the page counts (ADR 0001, "What counts as a listen").
const LISTEN_RULE: &str = "A listen is a track heard for half its length or 4 minutes, \
    whichever is shorter. Listening time adds up the time heard in listens; pauses and \
    skipped parts don't count.";

/// The plot of the listening time, without its axis labels.
const CHART_HEIGHT: f32 = 180.;
/// The width of the chart's value axis labels.
const VALUE_AXIS_WIDTH: f32 = 44.;
const BAR_HEIGHT: f32 = 14.;
/// The width of a ranking's names.
const LABEL_WIDTH: f32 = 200.;
/// Axis labels and bar values.
const AXIS_TEXT: f32 = 10. / 16.;

fn duration(seconds: i64) -> String {
    if seconds >= 3600 {
        format!("{} h {:02} min", seconds / 3600, seconds / 60 % 60)
    } else if seconds >= 60 {
        format!("{} min", seconds / 60)
    } else {
        format!("{seconds} s")
    }
}

fn range_label(range: StatsRange) -> &'static str {
    match range {
        StatsRange::Week => "7 days",
        StatsRange::Month => "30 days",
        StatsRange::Year => "1 year",
        StatsRange::Ever => "Ever",
    }
}

/// An axis from 0 to `top`, with a tick every `step`, for values up to
/// `max`: seconds shown in hours, minutes or seconds, or counts.
struct Axis {
    top: f64,
    step: f64,
    /// Seconds in a unit of the labels, and its name; `None` for counts.
    unit: Option<(f64, &'static str)>,
}

impl Axis {
    fn new(max: i64, time: bool) -> Self {
        let unit = time.then_some(if max >= 3600 {
            (3600., "h")
        } else if max >= 120 {
            (60., "min")
        } else {
            (1., "s")
        });
        let scale = unit.map_or(1., |(seconds, _)| seconds);
        let value = (max as f64 / scale).max(1.);
        // About four intervals, of 1, 2, 2.5 or 5 times a power of ten;
        // counts and seconds in whole units.
        let raw = value / 4.;
        let magnitude = 10f64.powf(raw.log10().floor());
        let mut step = [1., 2., 2.5, 5., 10.]
            .into_iter()
            .map(|m| m * magnitude)
            .find(|step| *step >= raw)
            .unwrap_or(10. * magnitude);
        if unit.is_none_or(|(_, name)| name == "s") {
            step = step.ceil();
        }
        Self {
            top: (value / step).ceil() * step * scale,
            step: step * scale,
            unit,
        }
    }

    /// Each tick: its share of the axis and its label.
    fn ticks(&self) -> Vec<(f32, String)> {
        let count = (self.top / self.step).round() as usize;
        (0..=count)
            .map(|i| {
                let value = self.step * i as f64;
                let label = match self.unit {
                    _ if i == 0 => "0".to_owned(),
                    Some((seconds, name)) => {
                        let units = value / seconds;
                        // Steps of 0.25 h need two decimals.
                        let units = (units * 100.).round() / 100.;
                        format!("{units} {name}")
                    }
                    None => format!("{value}"),
                };
                ((value / self.top) as f32, label)
            })
            .collect()
    }

    fn share(&self, value: i64) -> f32 {
        (value as f64 / self.top).clamp(0., 1.) as f32
    }
}

/// A section's title and, under it, what its values are.
fn heading(title: &'static str, subtitle: impl Into<SharedString>) -> gpui::Div {
    let t = theme();
    v_flex()
        .gap(px(2.))
        .child(
            div()
                .text_sm()
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(t.text_primary)
                .child(title),
        )
        .child(
            div()
                .text_xs()
                .text_color(t.text_muted)
                .child(subtitle.into()),
        )
}

fn axis_text(text: impl Into<SharedString>) -> gpui::Div {
    div()
        .text_size(rems(AXIS_TEXT))
        .text_color(theme().text_muted)
        .whitespace_nowrap()
        .child(text.into())
}

/// A key figure: what it is, its value big, a detail under it.
fn figure(
    id: &'static str,
    label: &'static str,
    value: String,
    size: f32,
    detail: Option<gpui::AnyElement>,
) -> gpui::Div {
    let t = theme();
    v_flex()
        .gap(px(2.))
        .child(div().text_xs().text_color(t.text_muted).child(label))
        .child(
            div()
                .text_size(rems(size / 16.))
                .line_height(rems((size + 6.) / 16.))
                .font_weight(FontWeight::BOLD)
                .text_color(t.text_primary)
                .child(selectable_text(id, value)),
        )
        .children(detail)
}

/// The first entries of a ranking as horizontal bars: the names at the
/// left, the bars over vertical gridlines, each value after its bar, the
/// axis under them.
fn ranking(
    title: &'static str,
    subtitle: &'static str,
    entries: &[StatsEntry],
    time: bool,
) -> gpui::Div {
    let t = theme();
    let section = v_flex()
        .flex_1()
        .min_w_0()
        .gap_3()
        .child(heading(title, subtitle));
    if entries.is_empty() {
        return section.child(axis_text("No listens."));
    }
    let axis = Axis::new(entries.iter().map(|e| e.value).max().unwrap_or(0), time);
    let ticks = axis.ticks();
    let two_lines = entries.iter().any(|e| !e.detail.is_empty());
    let row_height = px(if two_lines { 34. } else { 24. });
    // Room right of the longest bar for its value.
    let value_room = px(if time { 66. } else { 30. });
    // Each ranking has its own ids: the sections have none of their own.
    let id = |part: &str, row: usize| (SharedString::from(format!("stats-{title}-{part}")), row);

    // Cut names show whole when hovered.
    let labels = v_flex()
        .w(px(LABEL_WIDTH))
        .flex_none()
        .pr(px(10.))
        .children(entries.iter().map(|entry| {
            v_flex()
                .h(row_height)
                .justify_center()
                .child(reveal_text(
                    entry.name.clone().into(),
                    px(12.),
                    px(16.),
                    t.text_primary,
                    t.bg_surface,
                    true,
                ))
                .when(!entry.detail.is_empty(), |d| {
                    d.child(reveal_text(
                        entry.detail.clone().into(),
                        px(10.),
                        px(13.),
                        t.text_muted,
                        t.bg_surface,
                        true,
                    ))
                })
        }));
    let gridlines = div()
        .absolute()
        .size_full()
        .children(ticks.iter().map(|(share, _)| {
            div()
                .absolute()
                .top_0()
                .bottom_0()
                .left(relative(*share))
                .w(px(1.))
                .bg(t.divider)
        }));
    let bars = v_flex().children(entries.iter().enumerate().map(|(row, entry)| {
        let value = if time {
            duration(entry.value)
        } else {
            entry.value.to_string()
        };
        h_flex()
            .h(row_height)
            .items_center()
            .child(
                // Exactly its share: the value label goes into `value_room`.
                div()
                    .flex_none()
                    .h(px(BAR_HEIGHT))
                    .w(relative(axis.share(entry.value)))
                    .bg(t.accent),
            )
            .child(
                // Over the gridlines.
                div()
                    .flex_none()
                    .ml(px(2.))
                    .px(px(2.))
                    .bg(t.bg_surface)
                    .text_size(rems(AXIS_TEXT))
                    .line_height(px(BAR_HEIGHT))
                    .text_color(t.text_muted)
                    .whitespace_nowrap()
                    .child(selectable_text(id("value", row), value)),
            )
    }));
    let plot = h_flex()
        .border_l_1()
        .border_color(t.border)
        .pr(value_room)
        .flex_1()
        .min_w_0()
        .child(div().relative().w_full().child(gridlines).child(bars));
    let axis_labels = h_flex().child(div().w(px(LABEL_WIDTH)).flex_none()).child(
        div().flex_1().min_w_0().pr(value_room).child(
            div()
                .relative()
                .w_full()
                .h(px(14.))
                .children(ticks.into_iter().map(|(share, label)| {
                    // Centered on its gridline.
                    h_flex()
                        .absolute()
                        .left(relative(share))
                        .ml(px(-30.))
                        .w(px(60.))
                        .justify_center()
                        .child(axis_text(label))
                })),
        ),
    );
    section
        .child(h_flex().items_start().child(labels).child(plot))
        .child(axis_labels)
}

/// Points through `values` from `bounds`' left to right edge, 0 at the
/// bottom and `axis.top` at the top.
fn chart_points(values: &[i64], axis: &Axis, bounds: Bounds<Pixels>) -> Vec<Point<Pixels>> {
    let last = values.len().saturating_sub(1).max(1) as f32;
    values
        .iter()
        .enumerate()
        .map(|(i, value)| {
            let x = if values.len() == 1 {
                bounds.center().x
            } else {
                bounds.left() + bounds.size.width * (i as f32 / last)
            };
            point(x, bounds.bottom() - bounds.size.height * axis.share(*value))
        })
        .collect()
}

/// A smooth curve through `points` that never overshoots them (monotone
/// cubic, Fritsch–Carlson): no bump under 0 or over a peak.
fn smooth_curve(builder: &mut PathBuilder, points: &[Point<Pixels>]) {
    let n = points.len();
    if n < 3 {
        for p in &points[1..] {
            builder.line_to(*p);
        }
        return;
    }
    let x = |i: usize| f32::from(points[i].x);
    let y = |i: usize| f32::from(points[i].y);
    let slopes: Vec<f32> = (0..n - 1)
        .map(|i| (y(i + 1) - y(i)) / (x(i + 1) - x(i)))
        .collect();
    let mut tangents = vec![0.; n];
    tangents[0] = slopes[0];
    tangents[n - 1] = slopes[n - 2];
    for i in 1..n - 1 {
        tangents[i] = if slopes[i - 1] * slopes[i] <= 0. {
            0.
        } else {
            (slopes[i - 1] + slopes[i]) / 2.
        };
    }
    for i in 0..n - 1 {
        if slopes[i] == 0. {
            tangents[i] = 0.;
            tangents[i + 1] = 0.;
            continue;
        }
        let a = tangents[i] / slopes[i];
        let b = tangents[i + 1] / slopes[i];
        let h = a * a + b * b;
        if h > 9. {
            let scale = 3. / h.sqrt();
            tangents[i] = scale * a * slopes[i];
            tangents[i + 1] = scale * b * slopes[i];
        }
    }
    for i in 0..n - 1 {
        let dx = (x(i + 1) - x(i)) / 3.;
        builder.cubic_bezier_to(
            points[i + 1],
            point(px(x(i) + dx), px(y(i) + tangents[i] * dx)),
            point(px(x(i + 1) - dx), px(y(i + 1) - tangents[i + 1] * dx)),
        );
    }
}

/// The listening time of each bucket as a filled area under a smooth line,
/// with the value axis at the left, horizontal gridlines, and the first,
/// middle and last bucket under it. Hovering a bucket shows its time.
fn listening_chart(buckets: &[StatsEntry]) -> gpui::AnyElement {
    let t = theme();
    let values: Vec<i64> = buckets.iter().map(|b| b.value).collect();
    let axis = Axis::new(values.iter().copied().max().unwrap_or(0), true);
    let ticks = axis.ticks();
    let value_axis = div()
        .relative()
        .w(px(VALUE_AXIS_WIDTH))
        .flex_none()
        .h(px(CHART_HEIGHT))
        .children(ticks.iter().map(|(share, label)| {
            // Centered on its gridline.
            h_flex()
                .absolute()
                .right(px(6.))
                .bottom(relative(*share))
                .mb(px(-7.))
                .h(px(14.))
                .child(axis_text(label.clone()))
        }));
    let gridlines = div()
        .absolute()
        .size_full()
        .children(ticks.iter().map(|(share, _)| {
            div()
                .absolute()
                .left_0()
                .right_0()
                .bottom(relative(*share))
                .h(px(1.))
                .bg(t.divider)
        }));
    let accent = t.accent;
    let area = gpui::canvas(
        |_, _, _| {},
        move |bounds, _, window, _| {
            if values.is_empty() || bounds.size.width <= px(0.) {
                return;
            }
            let axis = Axis::new(values.iter().copied().max().unwrap_or(0), true);
            let points = chart_points(&values, &axis, bounds);
            let mut fill = PathBuilder::fill();
            fill.move_to(point(points[0].x, bounds.bottom()));
            fill.line_to(points[0]);
            smooth_curve(&mut fill, &points);
            fill.line_to(point(points[points.len() - 1].x, bounds.bottom()));
            fill.close();
            if let Ok(path) = fill.build() {
                window.paint_path(path, gpui::Rgba { a: 0.16, ..accent });
            }
            let mut line = PathBuilder::stroke(px(2.));
            line.move_to(points[0]);
            smooth_curve(&mut line, &points);
            if let Ok(path) = line.build() {
                window.paint_path(path, accent);
            }
        },
    )
    .absolute()
    .size_full();
    // A column per bucket, for its tooltip, centred on its point: the
    // points span the whole width, so the end columns are half as wide.
    let span = buckets.len().saturating_sub(1) as f32;
    let hover = h_flex()
        .absolute()
        .size_full()
        .children(buckets.iter().enumerate().map(|(i, bucket)| {
            let share = if span == 0. {
                1.
            } else if i == 0 || i as f32 == span {
                0.5 / span
            } else {
                1. / span
            };
            div()
                .id(("stats-bucket", i))
                .flex_none()
                .w(relative(share))
                .h_full()
                .tooltip(Tooltip::builder(
                    bucket.name.clone().into(),
                    vec![duration(bucket.value).into()],
                ))
        }));
    let plot = div()
        .relative()
        .flex_1()
        .min_w_0()
        .h(px(CHART_HEIGHT))
        .border_b_1()
        .border_color(t.border)
        .child(gridlines)
        .child(area)
        .child(hover);
    let middle = buckets.len() / 2;
    let dates = h_flex()
        .pl(px(VALUE_AXIS_WIDTH))
        .pt(px(4.))
        .justify_between()
        .children(
            [0, middle, buckets.len().saturating_sub(1)]
                .into_iter()
                .filter_map(|i| buckets.get(i))
                .map(|b| axis_text(b.detail.clone())),
        );
    v_flex()
        .child(h_flex().child(value_axis).child(plot))
        .child(dates)
        .into_any_element()
}

impl TapeRoot {
    pub(crate) fn request_listening_stats(&mut self, range: StatsRange) {
        self.stats_range = range;
        self.dispatch(AppCommand::Catalog(CatalogCommand::ShowListeningStats {
            range,
        }));
    }

    /// Asks where to save the range's listens as CSV, then writes them there.
    fn export_listens(&mut self, cx: &mut Context<Self>) {
        let range = self.listening_stats_view.range;
        let name = match range {
            StatsRange::Week => "tape-listens-7-days.csv",
            StatsRange::Month => "tape-listens-30-days.csv",
            StatsRange::Year => "tape-listens-1-year.csv",
            StatsRange::Ever => "tape-listens.csv",
        };
        let folder = std::env::home_dir().unwrap_or_default();
        let path = cx.prompt_for_new_path(&folder, Some(name));
        let app = self.app_shell.clone();
        cx.spawn(async move |this, cx| {
            let Ok(Ok(Some(path))) = path.await else {
                return;
            };
            let result: Result<PathBuf, String> = async {
                let csv = app.listens_csv(range).await.map_err(|e| e.to_string())?;
                let target = path.clone();
                cx.background_spawn(async move { std::fs::write(&target, csv) })
                    .await
                    .map_err(|e| e.to_string())?;
                Ok(path)
            }
            .await;
            let _ = this.update(cx, |this, cx| match result {
                Ok(path) => {
                    this.show_success_toast(format!("Listens saved to {}", path.display()), cx)
                }
                Err(error) => this.show_toast(format!("Cannot export listens: {error}"), false, cx),
            });
        })
        .detach();
    }

    pub(crate) fn render_listening_stats(&self, cx: &mut Context<Self>) -> gpui::AnyElement {
        let t = theme();
        let view = &self.listening_stats_view;
        let stats = &view.totals;
        let info = h_flex()
            .items_start()
            .gap_2()
            .px(px(12.))
            .py(px(9.))
            .rounded_md()
            .bg(t.bg_muted)
            .child(
                div()
                    .pt(px(1.))
                    .child(icon(Icon::CircleInfo, 14., t.icon_muted)),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .text_xs()
                    .text_color(t.text_muted)
                    .child(LISTEN_RULE),
            );
        let page = v_flex()
            .gap_5()
            .child(page_title(
                "Listening",
                format!("Every device in {}", self.library_info_view.library_name),
            ))
            .child(self.stats_controls(cx))
            .child(info);
        if stats.listens == 0 {
            return page
                .child(
                    div()
                        .py(px(40.))
                        .text_center()
                        .text_sm()
                        .text_color(t.text_muted)
                        .child(match view.range {
                            StatsRange::Ever => "No listening yet.".to_owned(),
                            _ => "No listening in this period.".to_owned(),
                        }),
                )
                .into_any_element();
        }

        let comparison = view.previous_seconds.filter(|s| *s > 0).map(|previous| {
            // Rounded first: no red "-0%".
            let change = ((stats.seconds as f64 / previous as f64 - 1.) * 100.).round();
            let color = if change >= 0. {
                t.success
            } else {
                t.text_error
            };
            h_flex()
                .gap_1()
                .text_xs()
                .child(
                    div()
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(color)
                        .child(format!("{change:+.0}%")),
                )
                .child(
                    div()
                        .text_color(t.text_muted)
                        .child(format!("vs {}", view.previous_label)),
                )
                .into_any_element()
        });
        let percent = if stats.library_tracks > 0 {
            stats.tracks * 100 / stats.library_tracks
        } else {
            0
        };
        let figures = h_flex()
            .items_start()
            .gap(px(36.))
            .child(figure(
                "stats-time",
                "Listening time",
                duration(stats.seconds),
                30.,
                comparison,
            ))
            .child(figure(
                "stats-listens",
                "Listens",
                stats.listens.to_string(),
                20.,
                None,
            ))
            .child(figure(
                "stats-tracks",
                "Tracks played",
                stats.tracks.to_string(),
                20.,
                Some(
                    div()
                        .text_xs()
                        .text_color(t.text_muted)
                        .child(format!("{percent}% of the library"))
                        .into_any_element(),
                ),
            ))
            .child(figure(
                "stats-days",
                "Days with music",
                format!("{} / {}", stats.days, view.days_in_range),
                20.,
                None,
            ));

        let (per, over) = match view.bucketing {
            StatsBucketing::Day => ("day", "Listening time per day"),
            StatsBucketing::Week => ("week", "Listening time per week"),
            StatsBucketing::Month => ("month", "Listening time per month"),
        };
        let chart = v_flex()
            .gap_3()
            .child(heading(
                over,
                format!("Time heard each {per}, {}", view.title),
            ))
            .child(listening_chart(&stats.buckets));

        page.child(figures)
            .child(chart)
            .child(ranking("Top artists", "Listens", &stats.artists, false))
            .child(ranking("Top albums", "Listens", &stats.albums, false))
            .child(ranking(
                "Tracks by listens",
                "Listens",
                &stats.top_tracks,
                false,
            ))
            .child(ranking(
                "Tracks by time",
                "Time heard",
                &stats.top_tracks_by_time,
                true,
            ))
            .child(ranking(
                "On which device",
                "Time heard",
                &stats.devices,
                true,
            ))
            .into_any_element()
    }

    /// The range, as a segmented control of the ranges worth offering, the
    /// days it covers, and the CSV export.
    fn stats_controls(&self, cx: &mut Context<Self>) -> gpui::AnyElement {
        let t = theme();
        let view = &self.listening_stats_view;
        let ranges = view.ranges.clone();
        let segments = h_flex()
            .p(px(2.))
            .gap(px(2.))
            .rounded_md()
            .bg(t.bg_muted)
            .children(ranges.into_iter().map(|range| {
                let selected = range == view.range;
                let label = range_label(range);
                div()
                    .id(label)
                    .px(px(10.))
                    .py(px(3.))
                    .rounded_sm()
                    .text_xs()
                    .cursor_pointer()
                    .text_color(if selected {
                        t.text_primary
                    } else {
                        t.text_muted
                    })
                    .when(selected, |d| {
                        d.bg(t.bg_surface)
                            .font_weight(FontWeight::SEMIBOLD)
                            .shadow_sm()
                    })
                    .when(!selected, |d| {
                        d.hover(|s| s.text_color(theme().text_primary))
                    })
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.request_listening_stats(range);
                        this.surfaces.notify(Surface::Overlay, cx);
                    }))
                    .child(label)
            }));
        let export: OnClick = Box::new(cx.listener(|this, _, _, cx| this.export_listens(cx)));
        h_flex()
            .justify_between()
            .gap_3()
            .child(
                h_flex().gap_3().child(segments).child(
                    div()
                        .text_xs()
                        .text_color(t.text_muted)
                        .child(selectable_text("stats-range", view.title.clone())),
                ),
            )
            .child(secondary_button("stats-export", "Export CSV", Some(export)))
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::Axis;

    #[test]
    fn axes_end_on_a_round_tick_above_the_largest_value() {
        let counts = Axis::new(142, false);
        assert_eq!((counts.top, counts.step), (150., 50.));
        assert_eq!(counts.ticks().last().unwrap().1, "150");
        let few = Axis::new(3, false);
        assert_eq!((few.top, few.step), (3., 1.));
        let hours = Axis::new(41 * 3600 + 600, true);
        assert_eq!(hours.ticks().last().unwrap().1, "60 h");
        let minutes = Axis::new(25 * 60, true);
        assert_eq!(
            minutes
                .ticks()
                .iter()
                .map(|t| t.1.as_str())
                .collect::<Vec<_>>(),
            ["0", "10 min", "20 min", "30 min"]
        );
        let none = Axis::new(0, true);
        assert!(none.top > 0.);
    }
}
