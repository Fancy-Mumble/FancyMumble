//! The Server health page as it is drawn: how the server is as a whole,
//! whether its process would pass its own liveness probe, four headline
//! numbers, the last hour as a chart, and every service with its latency,
//! load and gates.

use gpui::{
    AnyElement, Context, Hsla, IntoElement, ParentElement, SharedString, Styled, div, prelude::*,
    px,
};

use super::super::Shell;
use super::super::kit::{Banner, Button, Card, Emphasis, GroupTitle, Note, PageTitle, Size};
use super::files_view::local_time;
use super::health::HealthPage;
use super::server_parts::{empty, scrolled};
use crate::engine::{HealthLoad, HealthSample, HealthState, ServerHealth, ServiceHealth};
use crate::theme::Theme;
use crate::ui::widgets::EMPHASIS;
use crate::words::t;

/// How many bars the hour is drawn as. The server keeps a sample every few
/// seconds; a bar per sample would be thinner than a pixel.
const BARS: usize = 90;

/// The chart's height.
const CHART_HEIGHT: f32 = 64.0;

/// The page.
pub(super) fn render(page: &HealthPage, theme: &Theme, cx: &mut Context<Shell>) -> AnyElement {
    let refresh = Button::new("health-refresh", t!("Refresh"))
        .emphasis(Emphasis::Outlined)
        .size(Size::Compact)
        .start_icon("refresh-cw")
        .disabled(page.asking)
        .on_click(cx.listener(|shell, _, _, cx| shell.ask_health(cx)));
    let title = PageTitle::new(t!("Server health"))
        .below(20.0)
        .hint(t!(
            "How the server and each of its services are, as its own health collector sees them. Updated every few seconds while this page is open."
        ))
        .action(refresh);
    let body = match (&page.health, &page.error) {
        (None, None) => empty("health-asking", None, t!("Asking the server…"), theme),
        (None, Some(error)) => div().child(failed(error)).into_any_element(),
        (Some(health), error) => scrolled("health-body", body(health, page, error.as_ref(), theme)),
    };
    div()
        .id("admin-health-page")
        .flex_1()
        .min_h_0()
        .flex()
        .flex_col()
        .child(title)
        .child(body)
        .into_any_element()
}

fn failed(error: &SharedString) -> impl IntoElement + use<> {
    div()
        .debug_selector(|| "health-error".to_owned())
        .mb(px(12.0))
        .child(Banner::new(Note::Danger).child(format!(
            "{}: {error}",
            t!("Could not read the server's health")
        )))
}

fn body(
    health: &ServerHealth,
    page: &HealthPage,
    error: Option<&SharedString>,
    theme: &Theme,
) -> impl IntoElement + use<> {
    div()
        .flex()
        .flex_col()
        .when_some(error, |body, error| body.child(failed(error)))
        .child(summary(health, page, theme))
        .child(numbers(health, theme))
        .child(GroupTitle::new(t!("The last hour")).hint(t!(
            "Each bar is the slowest health check in its stretch of time, coloured by how the server stood."
        )).wide())
        .child(chart(&health.history, health.interval_ms, theme))
        .child(GroupTitle::new(format!("{} ({})", t!("Services"), health.services.len())).wide())
        .child(services(&health.services, theme))
        .when(!health.disabled.is_empty(), |body| {
            body.child(
                div()
                    .debug_selector(|| "health-disabled".to_owned())
                    .mt(px(10.0))
                    .text_size(px(11.5))
                    .text_color(theme.c.muted)
                    .child(t!(
                        "Switched off on this server: {{services}}",
                        services = health.disabled.join(", ")
                    )),
            )
        })
}

/// How the server is as a whole, and whether its process is live.
fn summary(health: &ServerHealth, page: &HealthPage, theme: &Theme) -> impl IntoElement + use<> {
    let counted = |state| {
        health
            .services
            .iter()
            .filter(|service| service.state == state)
            .count()
    };
    let says: SharedString = match health.state {
        HealthState::Ready => t!("Every service is ready"),
        HealthState::Warming => t!(
            "{{count}} service is warming up",
            "{{count}} services are warming up",
            count = counted(HealthState::Warming)
        ),
        HealthState::Warning => t!(
            "{{count}} service reports a warning",
            "{{count}} services report a warning",
            count = counted(HealthState::Warning)
        ),
        HealthState::Unreachable => t!(
            "{{count}} service does not answer",
            "{{count}} services do not answer",
            count = counted(HealthState::Unreachable)
        ),
        HealthState::Unknown => t!("The server's state is unknown"),
    };
    let live: Option<SharedString> = match health.live {
        Some(true) => Some(t!("Process live")),
        Some(false) => Some(t!("Process not live")),
        None => None,
    };
    let read = page
        .read_at_ms
        .map(|at| t!("Updated {{time}}", time = local_time(at)));
    div().mb(px(14.0)).child(
        Card::new()
            .px(px(14.0))
            .py(px(10.0))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .child(dot(colour(health.state, theme)))
                    .child(
                        div()
                            .debug_selector(|| "health-state".to_owned())
                            .flex_1()
                            .text_size(px(12.5))
                            .font_weight(EMPHASIS)
                            .child(says),
                    )
                    .when_some(live, |row, live| {
                        row.child(
                            div()
                                .debug_selector(|| "health-live".to_owned())
                                .flex()
                                .items_center()
                                .gap(px(6.0))
                                .text_size(px(11.5))
                                .child(dot(if health.live == Some(false) {
                                    theme.c.bad
                                } else {
                                    theme.c.ok
                                }))
                                .child(live),
                        )
                    }),
            )
            .children(health.stale.iter().map(|beat| {
                div()
                    .mt(px(6.0))
                    .pl(px(16.0))
                    .text_size(px(11.5))
                    .text_color(theme.c.bad)
                    .child(t!(
                        "{{name}}: silent for {{seconds}} s",
                        name = beat.name.clone(),
                        seconds = beat.seconds
                    ))
            }))
            .when_some(read, |card, read| {
                card.child(
                    div()
                        .mt(px(6.0))
                        .pl(px(16.0))
                        .text_size(px(10.5))
                        .text_color(theme.c.dim)
                        .child(read),
                )
            }),
    )
}

/// Four headline numbers, from the newest moment of the hour.
fn numbers(health: &ServerHealth, theme: &Theme) -> impl IntoElement + use<> {
    let ready = health
        .services
        .iter()
        .filter(|service| service.state == HealthState::Ready)
        .count();
    let newest = health.history.last();
    let slowest = newest.map_or_else(
        || ("-".to_owned(), None),
        |sample| {
            (
                millis(sample.worst_latency_us),
                (!sample.slowest.is_empty()).then(|| sample.slowest.clone()),
            )
        },
    );
    let busiest = newest.map_or_else(
        || ("-".to_owned(), None),
        |sample| {
            (
                format!("{}%", sample.busiest_percent),
                (!sample.busiest.is_empty()).then(|| sample.busiest.clone()),
            )
        },
    );
    let refused: u64 = health
        .services
        .iter()
        .flat_map(|service| &service.load)
        .map(|load| load.rejected)
        .sum();
    div()
        .flex()
        .flex_wrap()
        .gap(px(8.0))
        .child(stat(
            t!("Services ready"),
            format!("{ready} / {}", health.services.len()),
            None,
            theme,
        ))
        .child(stat(t!("Slowest check"), slowest.0, slowest.1, theme))
        .child(stat(t!("Busiest queue"), busiest.0, busiest.1, theme))
        .child(stat(
            t!("Refused, all time"),
            refused.to_string(),
            None,
            theme,
        ))
}

/// One headline number.
fn stat(
    label: SharedString,
    value: String,
    sub: Option<String>,
    theme: &Theme,
) -> impl IntoElement + use<> {
    div().flex_1().min_w(px(130.0)).child(
        Card::new()
            .px(px(14.0))
            .py(px(12.0))
            .child(div().text_size(px(17.0)).font_weight(EMPHASIS).child(value))
            .child(
                div()
                    .text_size(px(10.5))
                    .text_color(theme.c.muted)
                    .child(label),
            )
            .when_some(sub, |card, sub| {
                card.child(div().text_size(px(10.5)).text_color(theme.c.dim).child(sub))
            }),
    )
}

/// The hour as bars: each the slowest check of its stretch, in the colour of
/// the worst state the server was in during it.
fn chart(history: &[HealthSample], interval_ms: u64, theme: &Theme) -> impl IntoElement + use<> {
    let bars = buckets(history, BARS, per_bar(interval_ms));
    let tallest = bars
        .iter()
        .flatten()
        .map(|bar| bar.0)
        .max()
        .unwrap_or(0)
        .max(1);
    let card = Card::new().px(px(14.0)).py(px(12.0));
    if bars.is_empty() {
        return card
            .child(
                div()
                    .debug_selector(|| "health-chart-empty".to_owned())
                    .text_size(px(11.5))
                    .text_color(theme.c.muted)
                    .child(t!("No history yet.")),
            )
            .into_any_element();
    }
    card.child(
        div()
            .debug_selector(|| "health-chart".to_owned())
            .h(px(CHART_HEIGHT))
            .flex()
            .items_end()
            .gap(px(1.0))
            .children(bars.iter().map(|bar| {
                // A stretch before the server's memory begins is left empty,
                // so "an hour ago" means an hour ago on a server that has
                // only just started too.
                let Some((worst, state)) = bar else {
                    return div().flex_1();
                };
                #[expect(clippy::cast_precision_loss, reason = "a share of the chart")]
                let share = (*worst as f32 / tallest as f32).max(0.04);
                div()
                    .flex_1()
                    .h(px(CHART_HEIGHT * share))
                    .rounded_t(px(1.5))
                    .bg(colour(*state, theme))
            })),
    )
    .child(
        div()
            .mt(px(6.0))
            .flex()
            .justify_between()
            .text_size(px(10.5))
            .text_color(theme.c.dim)
            .child(t!("an hour ago"))
            .child(t!("highest {{value}}", value = millis(tallest)))
            .child(t!("now")),
    )
    .into_any_element()
}

/// How many samples one bar stands for, for the hour to fill [`BARS`] bars at
/// the collector's pace.
fn per_bar(interval_ms: u64) -> usize {
    let per_hour = 3_600_000 / interval_ms.max(1);
    usize::try_from(per_hour)
        .unwrap_or(usize::MAX)
        .div_ceil(BARS)
        .max(1)
}

/// `history` as `count` stretches of `per` samples, oldest first, the newest
/// stretch last: the slowest check in each and the worst state. Stretches
/// older than the history are `None`.
fn buckets(history: &[HealthSample], count: usize, per: usize) -> Vec<Option<(u64, HealthState)>> {
    if history.is_empty() {
        return Vec::new();
    }
    let per = per.max(1);
    let mut bars: Vec<Option<(u64, HealthState)>> = history
        .rchunks(per)
        .take(count)
        .map(|stretch| {
            let worst = stretch
                .iter()
                .map(|sample| sample.worst_latency_us)
                .max()
                .unwrap_or(0);
            let state = stretch
                .iter()
                .map(|sample| sample.state)
                .max_by_key(|state| severity(*state))
                .unwrap_or_default();
            Some((worst, state))
        })
        .collect();
    bars.resize(count, None);
    bars.reverse();
    bars
}

/// Every service, the troubled first.
fn services(list: &[ServiceHealth], theme: &Theme) -> impl IntoElement + use<> {
    let mut list: Vec<&ServiceHealth> = list.iter().collect();
    list.sort_by(|one, other| {
        severity(other.state)
            .cmp(&severity(one.state))
            .then_with(|| one.service.cmp(&other.service))
    });
    Card::new()
        .py(px(4.0))
        .children(list.into_iter().enumerate().map(|(index, service)| {
            let waiting: Vec<String> = service
                .gates
                .iter()
                .filter(|gate| gate.state != HealthState::Ready)
                .map(|gate| gate.name.clone())
                .collect();
            let note = if !service.error.is_empty() {
                Some(service.error.clone())
            } else if waiting.is_empty() {
                None
            } else {
                Some(t!("waiting on {{gates}}", gates = waiting.join(", ")).to_string())
            };
            let name = service.service.clone();
            div()
                .debug_selector(move || format!("health-service-{name}"))
                .px(px(14.0))
                .py(px(7.0))
                .when(index > 0, |row| row.border_t_1().border_color(theme.c.line))
                .flex()
                .items_center()
                .gap(px(10.0))
                .child(dot(colour(service.state, theme)))
                .child(
                    div()
                        .w(px(150.0))
                        .flex_none()
                        .truncate()
                        .text_size(px(12.0))
                        .font_weight(EMPHASIS)
                        .child(service.service.clone()),
                )
                .child(
                    div()
                        .w(px(70.0))
                        .flex_none()
                        .text_size(px(11.5))
                        .text_color(theme.c.muted)
                        .child(if service.state == HealthState::Unreachable {
                            "-".to_owned()
                        } else {
                            millis(service.latency_us)
                        }),
                )
                .child(
                    div()
                        .w(px(200.0))
                        .flex_none()
                        .truncate()
                        .text_size(px(11.5))
                        .text_color(theme.c.muted)
                        .children(busiest(&service.load)),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_size(px(11.5))
                        .text_color(if service.error.is_empty() {
                            theme.c.dim
                        } else {
                            theme.c.bad
                        })
                        .children(note),
                )
        }))
}

/// The fullest of a service's queues, as words: a share where it declares a
/// limit, a count where it does not.
fn busiest(load: &[HealthLoad]) -> Option<String> {
    let fullest = load.iter().max_by_key(|load| {
        (load.used * 1000)
            .checked_div(load.capacity)
            .unwrap_or(load.used)
    })?;
    Some(if fullest.capacity > 0 {
        format!("{} {}/{}", fullest.name, fullest.used, fullest.capacity)
    } else {
        format!(
            "{} {} ({} {})",
            fullest.name,
            fullest.used,
            t!("peak"),
            fullest.peak
        )
    })
}

/// A latency in microseconds, in the unit it reads best in.
fn millis(us: u64) -> String {
    if us < 1_000 {
        format!("{us} µs")
    } else {
        #[expect(clippy::cast_precision_loss, reason = "for display")]
        let ms = us as f64 / 1_000.0;
        format!("{ms:.1} ms")
    }
}

fn severity(state: HealthState) -> u8 {
    match state {
        HealthState::Ready => 0,
        HealthState::Unknown => 1,
        HealthState::Warning => 2,
        HealthState::Warming => 3,
        HealthState::Unreachable => 4,
    }
}

fn colour(state: HealthState, theme: &Theme) -> Hsla {
    match state {
        HealthState::Ready => theme.c.ok,
        HealthState::Warning | HealthState::Warming => theme.c.warn,
        HealthState::Unreachable => theme.c.bad,
        HealthState::Unknown => theme.c.dim,
    }
}

fn dot(color: Hsla) -> impl IntoElement {
    div().flex_none().size(px(8.0)).rounded_full().bg(color)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample(worst: u64, state: HealthState) -> HealthSample {
        HealthSample {
            observed_at_ms: 0,
            state,
            ready: 0,
            warming: 0,
            warning: 0,
            unreachable: 0,
            worst_latency_us: worst,
            slowest: String::new(),
            busiest_percent: 0,
            busiest: String::new(),
            rejected: 0,
        }
    }

    #[test]
    fn a_stretch_shows_its_slowest_check_and_its_worst_moment() {
        let history = [
            sample(100, HealthState::Ready),
            sample(900, HealthState::Ready),
            sample(50, HealthState::Unreachable),
            sample(60, HealthState::Ready),
        ];
        let bars = buckets(&history, 2, 2);
        assert_eq!(
            bars,
            vec![
                Some((900, HealthState::Ready)),
                Some((60, HealthState::Unreachable))
            ]
        );
    }

    #[test]
    fn an_hour_is_always_the_bars_asked() {
        let history: Vec<_> = (0..720).map(|at| sample(at, HealthState::Ready)).collect();
        let bars = buckets(&history, BARS, per_bar(5_000));
        assert_eq!(bars.len(), BARS);
        assert!(
            bars.iter().all(Option::is_some),
            "a full hour fills them all"
        );
    }

    #[test]
    fn a_server_just_started_fills_the_chart_from_the_right() {
        let history: Vec<_> = (0..7).map(|at| sample(at, HealthState::Ready)).collect();
        let bars = buckets(&history, BARS, per_bar(5_000));
        assert_eq!(bars.len(), BARS);
        assert!(bars[0].is_none(), "an hour ago, nothing yet");
        assert!(bars[BARS - 1].is_some(), "now is on the right");
    }

    #[test]
    fn a_queue_without_a_limit_is_a_count_not_a_share() {
        let load = [HealthLoad {
            name: "inflight".to_owned(),
            used: 2,
            peak: 5,
            capacity: 0,
            rejected: 0,
        }];
        let said = busiest(&load).expect("one queue");
        assert!(!said.contains('%') && said.contains("2"), "{said}");
    }
}
