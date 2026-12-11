//! The Server health page as it is drawn: how the server is as a whole,
//! whether its process would pass its own liveness probe, four headline
//! numbers, the last hour as a chart, and every service in a table that can
//! be put in order.
//!
//! Every number is read against something: a check time against what a
//! healthy service answers in, a queue against its limit where it has one.
//! What a number leaves out - the exact value, what is normal - is in the
//! tooltip of whatever shows it.

use std::ops::Range;

use gpui::{
    AnyElement, AnyView, App, AppContext as _, Context, Hsla, IntoElement, ParentElement, Render,
    SharedString, Styled, Window, div, prelude::*, px,
};

use super::super::Shell;
use super::super::kit::table::{Cell, Column, Direction, Table, Widths};
use super::super::kit::{Banner, Button, Card, Emphasis, GroupTitle, Note, PageTitle, Size};
use super::files_view::local_time;
use super::health::{HealthPage, SortKey};
use super::server_parts::{empty, scrolled};
use crate::engine::{HealthLoad, HealthSample, HealthState, ServerHealth, ServiceHealth};
use crate::theme::{ActiveTheme, Theme};
use crate::ui::bytes_in_words;
use crate::ui::widgets::EMPHASIS;
use crate::words::t;

/// How many bars the hour is drawn as. The server keeps a sample every few
/// seconds; a bar per sample would be thinner than a pixel.
const BARS: usize = 90;

/// The chart's height.
const CHART_HEIGHT: f32 = 72.0;

/// A health check answered in under this is a service doing well.
const QUICK_US: u64 = 5_000;
/// One that takes longer than this is slow to answer anybody.
const SLOW_US: u64 = 50_000;

/// A queue past this share of its limit is filling.
const FILLING: f32 = 0.7;
/// Past this, it is about to refuse.
const FULL: f32 = 0.9;

/// The columns the services can be put in order by, by where they stand.
const SORTED: [(usize, SortKey); 4] = [
    (0, SortKey::State),
    (1, SortKey::Service),
    (2, SortKey::Check),
    (3, SortKey::Load),
];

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
            "How the server and each of its services are, as its own health collector sees them. Updated every few seconds while this page is open; rest the pointer on a value for what it means."
        ))
        .action(refresh);
    let body = match (&page.health, &page.error) {
        (None, None) => empty("health-asking", None, t!("Asking the server…"), theme),
        (None, Some(error)) => div().child(failed(error)).into_any_element(),
        (Some(health), error) => {
            scrolled("health-body", body(health, page, error.as_ref(), theme, cx))
        }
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
    cx: &mut Context<Shell>,
) -> impl IntoElement + use<> {
    div()
        .flex()
        .flex_col()
        .when_some(error, |body, error| body.child(failed(error)))
        .child(summary(health, page, theme))
        .child(numbers(health, theme))
        .child(
            GroupTitle::new(t!("The last hour"))
                .hint(t!(
                    "Each bar is the slowest health check in its few minutes: green under 5 ms (the line), amber under 50 ms, red above, and the state's colour while a service was not ready."
                ))
                .wide(),
        )
        .child(chart(&health.history, health.interval_ms, theme))
        .child(GroupTitle::new(format!("{} ({})", t!("Services"), health.services.len())).wide())
        .child(services_table(page, cx))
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
                                .id("health-live")
                                .debug_selector(|| "health-live".to_owned())
                                .flex()
                                .items_center()
                                .gap(px(6.0))
                                .text_size(px(11.5))
                                .tooltip(tip(vec![
                                    t!("Whether the server would pass its own liveness check (/livez)."),
                                    t!("Not live means a background task or a service's connection has stopped and will not come back; the server is restarted when this stays so."),
                                ]))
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

/// Four headline numbers, from the newest moment of the hour, each with a
/// line under it and the same height as the others.
fn numbers(health: &ServerHealth, theme: &Theme) -> impl IntoElement + use<> {
    div()
        .flex()
        .flex_wrap()
        .gap(px(8.0))
        .children(tiles(health, theme).map(|tile| stat(tile, theme)))
}

/// The four headline tiles.
#[expect(
    clippy::too_many_lines,
    reason = "four tiles, each written out with its tooltip"
)]
fn tiles(health: &ServerHealth, theme: &Theme) -> [Tile; 4] {
    let total = health.services.len();
    let ready = health
        .services
        .iter()
        .filter(|service| service.state == HealthState::Ready)
        .count();
    let unready: Vec<String> = health
        .services
        .iter()
        .filter(|service| service.state != HealthState::Ready)
        .map(|service| service.service.clone())
        .collect();
    let newest = health.history.last();
    let slowest_us = newest.map_or(0, |sample| sample.worst_latency_us);
    let slowest_name = newest
        .map(|sample| sample.slowest.clone())
        .unwrap_or_default();
    let busiest = newest.map_or(0, |sample| sample.busiest_percent);
    let busiest_name = newest
        .map(|sample| sample.busiest.clone())
        .unwrap_or_default();
    let refused: u64 = health
        .services
        .iter()
        .flat_map(|service| &service.load)
        .map(|load| load.rejected)
        .sum();
    #[expect(clippy::cast_precision_loss, reason = "a share")]
    let busiest_share = busiest as f32 / 100.0;
    [
        Tile {
            id: "health-tile-ready",
            label: t!("Services ready"),
            value: format!("{ready} / {total}"),
            sub: if unready.is_empty() {
                t!("all answering")
            } else {
                unready.join(", ").into()
            },
            ink: if ready == total {
                theme.c.ok
            } else {
                theme.c.warn
            },
            tip: vec![
                t!("Services that answered their health check and have nothing left to warm up."),
                if unready.is_empty() {
                    t!("All {{count}} are ready.", count = total)
                } else {
                    t!("Not ready: {{names}}", names = unready.join(", "))
                },
            ],
        },
        Tile {
            id: "health-tile-slowest",
            label: t!("Slowest check"),
            value: millis(slowest_us),
            sub: if slowest_name.is_empty() {
                t!("no check yet")
            } else {
                slowest_name.clone().into()
            },
            ink: latency_colour(slowest_us, theme),
            tip: vec![
                t!(
                    "{{name}} took {{time}} to answer its health check.",
                    name = slowest_name,
                    time = exact_millis(slowest_us)
                ),
                t!(
                    "Under 5 ms is normal. Over 50 ms the service is slow to answer everybody, not only this check."
                ),
            ],
        },
        Tile {
            id: "health-tile-busiest",
            label: t!("Busiest queue"),
            value: format!("{busiest}%"),
            sub: if busiest_name.is_empty() {
                t!("no queue is filling")
            } else {
                busiest_name.into()
            },
            ink: share_colour(busiest_share, theme),
            tip: vec![
                t!("How full the fullest queue with a limit is."),
                t!("Up to 70 % is fine; past 90 % it is about to refuse new work."),
            ],
        },
        Tile {
            id: "health-tile-refused",
            label: t!("Refused"),
            value: count(refused),
            sub: t!("since the server started"),
            ink: if refused == 0 {
                theme.c.ok
            } else {
                theme.c.warn
            },
            tip: vec![
                t!(
                    "{{count}} requests turned away because a queue was full.",
                    count = refused
                ),
                t!("0 is normal; a number that keeps growing means a service cannot keep up."),
            ],
        },
    ]
}

/// One headline number: the value, what it is, a line about it, and what
/// its tooltip says.
struct Tile {
    id: &'static str,
    label: SharedString,
    value: String,
    sub: SharedString,
    ink: Hsla,
    tip: Vec<SharedString>,
}

/// A tile on a card as tall as its neighbours.
fn stat(tile: Tile, theme: &Theme) -> impl IntoElement + use<> {
    let id = tile.id;
    div()
        .id(id)
        .debug_selector(move || id.to_owned())
        .flex_1()
        .min_w(px(150.0))
        .flex()
        .flex_col()
        .tooltip(tip(tile.tip))
        .child(
            Card::new()
                .flex_1()
                .px(px(14.0))
                .py(px(12.0))
                .child(
                    div()
                        .text_size(px(17.0))
                        .font_weight(EMPHASIS)
                        .text_color(tile.ink)
                        .child(tile.value),
                )
                .child(
                    div()
                        .text_size(px(10.5))
                        .text_color(theme.c.muted)
                        .child(tile.label),
                )
                .child(
                    div()
                        .truncate()
                        .text_size(px(10.5))
                        .text_color(theme.c.dim)
                        .child(tile.sub),
                ),
        )
}

/// One bar of the chart: a stretch of the hour and the worst of it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Bar {
    worst_us: u64,
    state: HealthState,
    from_ms: u64,
    to_ms: u64,
    slowest: String,
    ready: u32,
    total: u32,
}

/// The hour as bars, over a scale of at least 10 ms so a quiet server's bars
/// stand well under the line rather than filling the chart; and the line at
/// what is normal.
fn chart(history: &[HealthSample], interval_ms: u64, theme: &Theme) -> impl IntoElement + use<> {
    let bars = buckets(history, BARS, per_bar(interval_ms));
    let tallest = bars
        .iter()
        .flatten()
        .map(|bar| bar.worst_us)
        .max()
        .unwrap_or(0);
    let scale = tallest.max(2 * QUICK_US);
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
    #[expect(clippy::cast_precision_loss, reason = "a share of the chart")]
    let line = CHART_HEIGHT * (QUICK_US as f32 / scale as f32);
    let normal = theme.c.ok.opacity(0.5);
    card.child(
        div()
            .flex()
            .gap(px(8.0))
            // The scale, beside the bars.
            .child(scale_column(scale, line, normal, theme))
            .child(
                div()
                    .debug_selector(|| "health-chart".to_owned())
                    .flex_1()
                    .relative()
                    .h(px(CHART_HEIGHT))
                    .flex()
                    .items_end()
                    .gap(px(1.0))
                    .children(bars.iter().enumerate().map(|(at, bar)| {
                        // A stretch before the server's memory begins is left
                        // empty, so "an hour ago" means an hour ago on a
                        // server that has only just started too.
                        let Some(bar) = bar else {
                            return div().flex_1().into_any_element();
                        };
                        #[expect(clippy::cast_precision_loss, reason = "a share of the chart")]
                        let share = (bar.worst_us as f32 / scale as f32).clamp(0.03, 1.0);
                        div()
                            .id(("health-bar", at))
                            .debug_selector(move || format!("health-bar-{at}"))
                            .flex_1()
                            .h(px(CHART_HEIGHT * share))
                            .rounded_t(px(1.5))
                            .bg(if bar.state == HealthState::Ready {
                                latency_colour(bar.worst_us, theme)
                            } else {
                                colour(bar.state, theme)
                            })
                            .hover(|style| style.opacity(0.75))
                            .tooltip(tip(bar_words(bar)))
                            .into_any_element()
                    }))
                    // What is normal, across the bars.
                    .child(
                        div()
                            .absolute()
                            .left_0()
                            .right_0()
                            .bottom(px(line))
                            .h(px(1.0))
                            .bg(normal),
                    ),
            ),
    )
    .child(
        div()
            .mt(px(6.0))
            .ml(px(60.0))
            .flex()
            .justify_between()
            .text_size(px(10.5))
            .text_color(theme.c.dim)
            .child(t!("an hour ago"))
            .child(t!("now")),
    )
    .into_any_element()
}

/// The chart's scale: its top, the normal line, and 0.
fn scale_column(scale: u64, line: f32, normal: Hsla, theme: &Theme) -> impl IntoElement + use<> {
    div()
        .w(px(52.0))
        .h(px(CHART_HEIGHT))
        .flex_none()
        .relative()
        .text_size(px(10.0))
        .text_color(theme.c.dim)
        .child(
            div()
                .absolute()
                .top(px(-6.0))
                .right_0()
                .child(millis(scale)),
        )
        .child(
            div()
                .absolute()
                .bottom(px(line - 6.0))
                .right_0()
                .text_color(normal)
                .child(millis(QUICK_US)),
        )
        // The baseline says 0 unless the normal line's label stands where
        // it would.
        .when(line > 14.0, |scale| {
            scale.child(div().absolute().bottom(px(-6.0)).right_0().child("0"))
        })
}

/// What one bar's tooltip says.
fn bar_words(bar: &Bar) -> Vec<SharedString> {
    let mut words = vec![
        format!("{} – {}", clock(bar.from_ms), clock(bar.to_ms)).into(),
        t!(
            "Slowest check: {{time}} ({{name}})",
            time = exact_millis(bar.worst_us),
            name = bar.slowest.clone()
        ),
        t!(
            "{{ready}} of {{total}} services ready",
            ready = bar.ready,
            total = bar.total
        ),
    ];
    if bar.state != HealthState::Ready {
        words.push(state_word(bar.state));
    }
    words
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
/// stretch last. Stretches older than the history are `None`.
pub(super) fn buckets(history: &[HealthSample], count: usize, per: usize) -> Vec<Option<Bar>> {
    let per = per.max(1);
    let mut bars: Vec<Option<Bar>> = history
        .rchunks(per)
        .take(count)
        .filter_map(|stretch| {
            let slowest = stretch
                .iter()
                .max_by_key(|sample| sample.worst_latency_us)?;
            let fewest_ready = stretch.iter().min_by_key(|sample| sample.ready)?;
            let state = stretch
                .iter()
                .map(|sample| sample.state)
                .max_by_key(|state| severity(*state))
                .unwrap_or_default();
            Some(Some(Bar {
                worst_us: slowest.worst_latency_us,
                state,
                from_ms: stretch.first().map_or(0, |sample| sample.observed_at_ms),
                to_ms: stretch.last().map_or(0, |sample| sample.observed_at_ms),
                slowest: slowest.slowest.clone(),
                ready: fewest_ready.ready,
                total: fewest_ready.ready
                    + fewest_ready.warming
                    + fewest_ready.warning
                    + fewest_ready.unreachable,
            }))
        })
        .collect();
    if bars.is_empty() {
        return bars;
    }
    bars.resize(count, None);
    bars.reverse();
    bars
}

/// The services' columns, the one they are in order by marked.
fn columns(sort: (SortKey, Direction)) -> Vec<Column> {
    let sorted = |at: usize, column: Column| {
        let key = SORTED
            .iter()
            .find(|(place, _)| *place == at)
            .map(|(_, key)| *key);
        column.sortable(key.filter(|key| *key == sort.0).map(|_| sort.1))
    };
    vec![
        sorted(0, Column::new(t!("State")).least(130.0)),
        sorted(1, Column::new(t!("Service"))),
        sorted(2, Column::new(t!("Check")).least(96.0)),
        sorted(3, Column::new(t!("Busiest queue")).least(280.0)),
        Column::new(t!("Waiting on")),
    ]
}

/// The table's widths, measured over every service.
pub(super) fn widths(page: &HealthPage, theme: &Theme, cx: &App) -> Widths {
    let services = page
        .health
        .as_ref()
        .map(|health| health.services.as_slice())
        .unwrap_or_default();
    Widths::measure(
        &columns(page.sort),
        services.iter().map(|service| {
            vec![
                Cell::Text(state_word(service.state)),
                Cell::Strong(service.service.clone().into()),
                Cell::Text(millis(service.latency_us).into()),
                Cell::Text(SharedString::default()),
                Cell::Text(waiting(service).unwrap_or_default().into()),
            ]
        }),
        theme,
        cx,
    )
}

fn services_table(page: &HealthPage, cx: &mut Context<Shell>) -> AnyElement {
    Table::new(
        "health-services",
        columns(page.sort),
        &page.widths,
        page.order.len(),
        cx.processor(rows),
    )
    .on_sort(cx.listener(|shell, at: &usize, _, cx| {
        if let Some((_, key)) = SORTED.iter().find(|(place, _)| place == at) {
            shell.sort_health(*key, cx);
        }
    }))
    .into_any_element()
}

/// The cells of the services in `range`, in the page's order.
fn rows(
    shell: &mut Shell,
    range: Range<usize>,
    _: &mut Window,
    cx: &mut Context<Shell>,
) -> Vec<Vec<Cell>> {
    let theme = ActiveTheme::get(cx);
    let Some(page) = shell.health_page() else {
        return Vec::new();
    };
    let Some(health) = page.health.as_ref() else {
        return Vec::new();
    };
    range
        .filter_map(|row| {
            let service = health.services.get(*page.order.get(row)?)?;
            Some(cells(row, service, &theme))
        })
        .collect()
}

fn cells(row: usize, service: &ServiceHealth, theme: &Theme) -> Vec<Cell> {
    let name = service.service.clone();
    let unreachable = service.state == HealthState::Unreachable;
    let state = div()
        .id(("health-state-cell", row))
        .debug_selector({
            let name = name.clone();
            move || format!("health-service-{name}")
        })
        .flex()
        .items_center()
        .gap(px(7.0))
        .text_size(px(12.0))
        .text_color(theme.c.muted)
        .tooltip(tip(state_words(service)))
        .child(dot(colour(service.state, theme)))
        .child(state_word(service.state));
    let check = div()
        .id(("health-check-cell", row))
        .text_size(px(12.0))
        .text_color(if unreachable {
            theme.c.dim
        } else {
            latency_colour(service.latency_us, theme)
        })
        .tooltip(tip(vec![
            t!(
                "Its health check answered in {{time}}.",
                time = exact_millis(service.latency_us)
            ),
            t!("Under 5 ms is normal. Over 50 ms the service is slow to answer everybody, not only this check."),
        ]))
        .child(if unreachable {
            "-".to_owned()
        } else {
            millis(service.latency_us)
        });
    let load = div()
        .id(("health-load-cell", row))
        .debug_selector({
            let name = name.clone();
            move || format!("health-load-{name}")
        })
        .min_w_0()
        .flex()
        .items_center()
        .gap(px(8.0))
        .text_size(px(12.0))
        .tooltip(marked_tip(load_words(&service.load)))
        .children(busiest(&service.load, theme));
    vec![
        Cell::Own(state.into_any_element()),
        Cell::Strong(name.into()),
        Cell::Own(check.into_any_element()),
        Cell::Own(load.into_any_element()),
        Cell::Text(waiting(service).unwrap_or_default().into()),
    ]
}

/// What a service is still waiting on, or why it does not answer.
fn waiting(service: &ServiceHealth) -> Option<String> {
    if !service.error.is_empty() {
        return Some(service.error.clone());
    }
    let gates: Vec<&str> = service
        .gates
        .iter()
        .filter(|gate| gate.state != HealthState::Ready)
        .map(|gate| gate.name.as_str())
        .collect();
    (!gates.is_empty()).then(|| gates.join(", "))
}

/// The tooltip of a service's state: the state, and every gate.
fn state_words(service: &ServiceHealth) -> Vec<SharedString> {
    let mut words = vec![state_meaning(service.state)];
    for gate in &service.gates {
        words.push(format!("{}: {}", gate.name, state_word(gate.state)).into());
    }
    if !service.error.is_empty() {
        words.push(service.error.clone().into());
    }
    words
}

/// The fullest of a service's queues, drawn: its name, how much, and where
/// it has a limit, a bar of how full.
fn busiest(load: &[HealthLoad], theme: &Theme) -> Vec<AnyElement> {
    let Some(fullest) = load
        .iter()
        .max_by(|one, other| fullness_of(one).total_cmp(&fullness_of(other)))
    else {
        return vec![div().text_color(theme.c.dim).child("-").into_any_element()];
    };
    let mut parts = vec![
        div()
            .min_w_0()
            .truncate()
            .text_color(theme.c.muted)
            .child(load_name(&fullest.name))
            .into_any_element(),
    ];
    if fullest.capacity > 0 {
        #[expect(clippy::cast_precision_loss, reason = "a share")]
        let share = (fullest.used as f32 / fullest.capacity as f32).clamp(0.0, 1.0);
        parts.push(
            div()
                .flex_none()
                .w(px(48.0))
                .h(px(5.0))
                .rounded_full()
                .bg(theme.c.card2)
                .overflow_hidden()
                .child(
                    div()
                        .h_full()
                        .w(gpui::relative(share))
                        .bg(share_colour(share, theme)),
                )
                .into_any_element(),
        );
        parts.push(
            div()
                .flex_none()
                .text_color(share_colour(share, theme))
                .child(format!(
                    "{} / {}",
                    amount(&fullest.name, fullest.used),
                    amount(&fullest.name, fullest.capacity)
                ))
                .into_any_element(),
        );
    } else {
        parts.push(
            div()
                .flex_none()
                .text_color(theme.c.text)
                .child(amount(&fullest.name, fullest.used))
                .into_any_element(),
        );
    }
    parts
}

/// The tooltip of a service's queues: each of them, exactly, bright, and
/// under it what it means.
fn load_words(load: &[HealthLoad]) -> Vec<(SharedString, bool)> {
    if load.is_empty() {
        return vec![(t!("This service reports no queues."), true)];
    }
    let mut words = Vec::new();
    for queue in load {
        let line = if queue.capacity > 0 {
            t!(
                "{{name}}: {{used}} of {{limit}} (peak {{peak}}, refused {{refused}})",
                name = load_name(&queue.name),
                used = exact(&queue.name, queue.used),
                limit = exact(&queue.name, queue.capacity),
                peak = exact(&queue.name, queue.peak),
                refused = queue.rejected
            )
        } else {
            t!(
                "{{name}}: {{used}} (peak {{peak}}, no limit)",
                name = load_name(&queue.name),
                used = exact(&queue.name, queue.used),
                peak = exact(&queue.name, queue.peak)
            )
        };
        words.push((line, true));
        if let Some(about) = load_about(&queue.name) {
            words.push((about, false));
        }
    }
    words
}

/// What the server calls a queue, in words.
fn load_name(name: &str) -> SharedString {
    match name {
        "requests in flight" | "inflight" | "in flight" => t!("Requests in flight"),
        "connections" => t!("Connections"),
        "handshakes.pending" => t!("Logins in progress"),
        "resume.sessions" => t!("Resumable sessions"),
        "resume.bytes" => t!("Resume buffer"),
        "sessions.in_use" => t!("Sessions"),
        "control queue" => t!("Control queue"),
        "control queue (worst client)" => t!("Control queue (worst client)"),
        "watches" => t!("Watch parties"),
        "shares" => t!("Screen shares"),
        "viewers" => t!("Viewers"),
        other => {
            let words = other.replace(['.', '_'], " ");
            let mut letters = words.chars();
            letters
                .next()
                .map(|first| first.to_uppercase().chain(letters).collect::<String>())
                .unwrap_or_default()
                .into()
        }
    }
}

/// What a queue's number means, where it is not obvious.
fn load_about(name: &str) -> Option<SharedString> {
    match name {
        "requests in flight" | "inflight" | "in flight" => Some(t!(
            "Requests being answered now. 1 is normally this page's own health check; a number that stays high means requests are piling up."
        )),
        "resume.bytes" => Some(t!(
            "What is kept so a client that drops can pick up where it was. It grows with the people online and is let go of as they leave."
        )),
        "handshakes.pending" => Some(t!(
            "Logins started and not yet finished. Above a handful for long means logins are stuck."
        )),
        "control queue (worst client)" => Some(t!(
            "What waits to be sent to the slowest client. Near the limit, that client is about to be disconnected."
        )),
        _ => None,
    }
}

/// Whether a queue counts bytes.
fn is_bytes(name: &str) -> bool {
    name.ends_with("bytes")
}

/// A queue's value as the table shows it: bytes in their unit, a large count
/// with its prefix.
fn amount(name: &str, value: u64) -> String {
    if is_bytes(name) {
        bytes_in_words(value)
    } else {
        count(value)
    }
}

/// A queue's value exactly, for a tooltip.
fn exact(name: &str, value: u64) -> String {
    if is_bytes(name) && value >= 1024 {
        format!("{} ({value} B)", bytes_in_words(value))
    } else {
        value.to_string()
    }
}

/// A count, with k, M or G once it is large.
fn count(value: u64) -> String {
    #[expect(clippy::cast_precision_loss, reason = "for display")]
    let scaled = |by: f64, unit: &str| {
        let value = value as f64 / by;
        if value < 10.0 {
            format!("{value:.1} {unit}")
        } else {
            format!("{value:.0} {unit}")
        }
    };
    match value {
        0..10_000 => value.to_string(),
        10_000..1_000_000 => scaled(1e3, "k"),
        1_000_000..1_000_000_000 => scaled(1e6, "M"),
        _ => scaled(1e9, "G"),
    }
}

/// How full a service's fullest queue is, for putting them in order: a
/// share from 0 up where there is a limit; below 0, ordered by count, where
/// there is none, so a queue with no limit never outranks one that has one.
pub(super) fn fullness(load: &[HealthLoad]) -> f32 {
    load.iter().map(fullness_of).fold(-1.0, f32::max)
}

#[expect(clippy::cast_precision_loss, reason = "a share")]
fn fullness_of(load: &HealthLoad) -> f32 {
    if load.capacity > 0 {
        load.used as f32 / load.capacity as f32
    } else {
        // In (-1, 0): more used is nearer 0.
        -1.0 / (1.0 + load.used as f32)
    }
}

/// A latency in microseconds, in the unit it reads best in.
fn millis(us: u64) -> String {
    if us < 1_000 {
        return format!("{us} µs");
    }
    #[expect(clippy::cast_precision_loss, reason = "for display")]
    let ms = us as f64 / 1_000.0;
    if ms < 100.0 {
        format!("{ms:.1} ms")
    } else if ms < 10_000.0 {
        format!("{ms:.0} ms")
    } else {
        format!("{:.1} s", ms / 1_000.0)
    }
}

/// A latency to the microsecond, for a tooltip.
fn exact_millis(us: u64) -> String {
    #[expect(clippy::cast_precision_loss, reason = "for display")]
    let ms = us as f64 / 1_000.0;
    format!("{ms:.3} ms")
}

/// The time of day of `at_ms`, to the second.
fn clock(at_ms: u64) -> String {
    use chrono::TimeZone as _;
    i64::try_from(at_ms)
        .ok()
        .and_then(|at| chrono::Local.timestamp_millis_opt(at).single())
        .map(|at| at.format("%H:%M:%S").to_string())
        .unwrap_or_default()
}

pub(super) fn severity(state: HealthState) -> u8 {
    match state {
        HealthState::Ready => 0,
        HealthState::Unknown => 1,
        HealthState::Warning => 2,
        HealthState::Warming => 3,
        HealthState::Unreachable => 4,
    }
}

fn state_word(state: HealthState) -> SharedString {
    match state {
        HealthState::Ready => t!("Ready"),
        HealthState::Warming => t!("Warming up"),
        HealthState::Warning => t!("Warning"),
        HealthState::Unreachable => t!("Not answering"),
        HealthState::Unknown => t!("Unknown"),
    }
}

fn state_meaning(state: HealthState) -> SharedString {
    match state {
        HealthState::Ready => t!("Ready: it answers and has everything it needs."),
        HealthState::Warming => t!(
            "Warming up: it answers, but is still loading what it needs; it takes no traffic until it has."
        ),
        HealthState::Warning => t!("Warning: it works, with something degraded."),
        HealthState::Unreachable => t!("Not answering: the collector could not reach it."),
        HealthState::Unknown => {
            t!("Unknown: the server named a state this client does not know.")
        }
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

fn latency_colour(us: u64, theme: &Theme) -> Hsla {
    if us < QUICK_US {
        theme.c.ok
    } else if us < SLOW_US {
        theme.c.warn
    } else {
        theme.c.bad
    }
}

fn share_colour(share: f32, theme: &Theme) -> Hsla {
    if share < FILLING {
        theme.c.ok
    } else if share < FULL {
        theme.c.warn
    } else {
        theme.c.bad
    }
}

fn dot(color: Hsla) -> impl IntoElement {
    div().flex_none().size(px(8.0)).rounded_full().bg(color)
}

/// A tooltip of a few lines, the first in the text's ink and the rest
/// quieter: what a value is, then what is normal.
struct Lines(Vec<(SharedString, bool)>);

/// How wide a tip is whose lines wrap.
const TIP_WIDTH: f32 = 360.0;
/// The longest line that fits on one line of a tip that wide.
const TIP_FITS: usize = 52;

impl Render for Lines {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = ActiveTheme::get(cx);
        // Wrapped words need a width to be measured against: with only a
        // most, a line was laid out as one and painted as two, over the next.
        // A tip whose lines all fit stays as narrow as they are.
        let wraps = self
            .0
            .iter()
            .any(|(line, _)| line.chars().count() > TIP_FITS);
        div()
            .debug_selector(|| "health-tip".to_owned())
            .mt(px(6.0))
            .when(wraps, |tip| tip.w(px(TIP_WIDTH)))
            .px(px(10.0))
            .py(px(7.0))
            .rounded(theme.skin.radius_sm)
            .bg(theme.c.card2)
            .border_1()
            .border_color(theme.c.line2)
            .text_size(px(12.0))
            .line_height(px(17.0))
            .flex()
            .flex_col()
            .gap(px(3.0))
            .children(self.0.iter().enumerate().map(|(at, (line, strong))| {
                div()
                    .debug_selector(move || format!("health-tip-line-{at}"))
                    .w_full()
                    .text_color(if *strong { theme.c.text } else { theme.c.muted })
                    .child(line.clone())
            }))
    }
}

/// A tip whose first line is what the value is and the rest what it means.
fn tip(lines: Vec<SharedString>) -> impl Fn(&mut Window, &mut App) -> AnyView + 'static {
    marked_tip(
        lines
            .into_iter()
            .enumerate()
            .map(|(at, line)| (line, at == 0))
            .collect(),
    )
}

/// A tip whose lines say for themselves which are values (`true`, bright)
/// and which explain them.
fn marked_tip(
    lines: Vec<(SharedString, bool)>,
) -> impl Fn(&mut Window, &mut App) -> AnyView + 'static {
    move |_, cx| cx.new(|_| Lines(lines.clone())).into()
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

    fn worst(bars: &[Option<Bar>]) -> Vec<Option<(u64, HealthState)>> {
        bars.iter()
            .map(|bar| bar.as_ref().map(|bar| (bar.worst_us, bar.state)))
            .collect()
    }

    #[test]
    fn a_stretch_shows_its_slowest_check_and_its_worst_moment() {
        let history = [
            sample(100, HealthState::Ready),
            sample(900, HealthState::Ready),
            sample(50, HealthState::Unreachable),
            sample(60, HealthState::Ready),
        ];
        assert_eq!(
            worst(&buckets(&history, 2, 2)),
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
    fn a_queue_without_a_limit_never_outranks_one_about_to_refuse() {
        let queue = |used, capacity| HealthLoad {
            name: "q".to_owned(),
            used,
            peak: used,
            capacity,
            rejected: 0,
        };
        assert!(fullness(&[queue(50_000, 0)]) < fullness(&[queue(0, 100)]));
        assert!(
            fullness(&[queue(5, 0)]) < fullness(&[queue(50, 0)]),
            "more is fuller"
        );
    }

    #[test]
    fn large_values_carry_their_prefix_and_bytes_their_unit() {
        assert_eq!(count(999), "999");
        assert_eq!(count(38_065), "38 k");
        assert_eq!(count(2_500_000), "2.5 M");
        assert_eq!(amount("resume.bytes", 38_065), "37 KiB");
        assert_eq!(amount("connections", 12), "12");
    }

    #[test]
    fn every_queue_starling_reports_has_words() {
        for name in [
            "requests in flight",
            "connections",
            "handshakes.pending",
            "resume.sessions",
            "resume.bytes",
            "sessions.in_use",
            "control queue (worst client)",
        ] {
            let said = load_name(name);
            assert!(!said.contains('.'), "{name} is shown as {said}");
            assert!(
                said.chars().next().is_some_and(char::is_uppercase),
                "{said}"
            );
        }
    }
}
