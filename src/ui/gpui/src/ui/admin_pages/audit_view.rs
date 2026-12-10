//! The Audit log page as it is drawn: the search with the live tail, the
//! entries with the one open, and the configuration half with the hash
//! chain's check.

use gpui::{
    AnyElement, Context, Hsla, IntoElement, ParentElement, SharedString, Styled, Window, div,
    prelude::*, px,
};

use super::super::Shell;
use super::super::kit::table::{Cell, Column, Table, Widths};
use super::super::kit::{
    Banner, Button, Card, Emphasis, Note, PageTitle, Segmented, Select, Size, TextBox,
};
use super::audit::{Audit, Half};
use super::files_view::local_time;
use super::server_parts::{badge, empty, scrolled};
use crate::engine::AuditEntry;
use crate::theme::{ActiveTheme, Theme};
use crate::ui::widgets::EMPHASIS;
use crate::words::t;

/// The page.
pub(super) fn render(
    page: &Audit,
    shell: &Shell,
    theme: &Theme,
    cx: &mut Context<Shell>,
) -> AnyElement {
    // Offered only by a server that keeps a log, as the web UI's tab is.
    let title = PageTitle::new(t!("Audit log")).below(20.0);
    let halves = Segmented::new(
        "audit-half",
        [t!("Results"), t!("Configuration")],
        usize::from(page.half == Half::Config),
    )
    .on_choose(cx.listener(|shell, at: &usize, _, cx| {
        let half = if *at == 1 {
            Half::Config
        } else {
            Half::Results
        };
        shell.audit_half(half, cx);
    }));
    let body = match page.half {
        Half::Results => results(page, shell, theme, cx),
        Half::Config => config(page, theme, cx),
    };
    div()
        .id("admin-audit-page")
        .flex_1()
        .min_h_0()
        .flex()
        .flex_col()
        .child(title.action(halves))
        .child(scrolled("audit-body", body))
        .into_any_element()
}

/// The search, the entry open, and the entries.
fn results(page: &Audit, shell: &Shell, theme: &Theme, cx: &mut Context<Shell>) -> AnyElement {
    let search = page.search.clone();
    let run = Button::new(
        "audit-run",
        if page.loading {
            t!("Searching…")
        } else {
            t!("Search")
        },
    )
    .emphasis(Emphasis::Contained)
    .size(Size::Compact)
    .start_icon("search")
    .disabled(page.loading)
    .on_click(cx.listener(move |shell, _, _, cx| {
        let typed = search.read(cx).text().to_owned();
        shell.run_audit_search(typed, cx);
    }));
    let live = page.live;
    let tail = Button::new("audit-live", t!("Live"))
        .emphasis(if live {
            Emphasis::Contained
        } else {
            Emphasis::Outlined
        })
        .size(Size::Compact)
        .on_click(cx.listener(move |shell, _, _, cx| shell.audit_set_live(!live, cx)));
    let problem = page.parse_error.clone().or_else(|| page.error.clone());
    div()
        .flex()
        .flex_col()
        .child(
            div()
                .mb(px(12.0))
                .flex()
                .flex_wrap()
                .items_center()
                .gap(px(6.0))
                .child(
                    div()
                        .flex_1()
                        .min_w(px(260.0))
                        .child(TextBox::new(page.search.clone())),
                )
                .child(run)
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(6.0))
                        .child(div().size(px(8.0)).rounded_full().bg(if live {
                            theme.c.ok
                        } else {
                            theme.c.dim
                        }))
                        .child(tail),
                ),
        )
        .when(!page.sql_mode(page.search.read(cx).text()), |results| {
            results.child(quick_filters(page, theme, cx))
        })
        .when_some(problem, |results, problem| {
            results.child(
                div()
                    .debug_selector(|| "audit-error".to_owned())
                    .mb(px(12.0))
                    .child(Banner::new(Note::Danger).child(problem)),
            )
        })
        .when_some(page.opened().cloned(), |results, entry| {
            results.child(detail(&entry, theme, cx))
        })
        .child(table(page, shell, theme, cx))
        .child(foot(page, theme, cx))
        .into_any_element()
}

/// The durations the Since filter offers, and the sources and severities
/// a server records: the web UI's quick-filter rail.
const SINCE: [&str; 5] = ["", "1h", "24h", "7d", "30d"];
const SOURCES: [&str; 4] = ["", "server", "client", "plugin"];
const SEVERITIES: [&str; 5] = ["", "info", "notice", "warning", "critical"];

/// Since, source and severity, each a choice that searches at once.
fn quick_filters(page: &Audit, theme: &Theme, cx: &mut Context<Shell>) -> impl IntoElement + use<> {
    let filters = &page.filters;
    let named = |values: &[&'static str], none: SharedString| -> Vec<SharedString> {
        values
            .iter()
            .map(|value| {
                if value.is_empty() {
                    none.clone()
                } else {
                    SharedString::new_static(value)
                }
            })
            .collect()
    };
    let at =
        |values: &[&str], value: &str| values.iter().position(|one| *one == value).unwrap_or(0);
    let labelled = |label: SharedString, select: Select| {
        div()
            .flex()
            .items_center()
            .gap(px(6.0))
            .child(
                div()
                    .text_size(px(11.0))
                    .text_color(theme.c.muted)
                    .child(label),
            )
            .child(select)
    };
    div()
        .debug_selector(|| "audit-quick-filters".to_owned())
        .mb(px(12.0))
        .flex()
        .flex_wrap()
        .items_center()
        .gap(px(14.0))
        .child(labelled(
            t!("Since"),
            Select::new(
                "audit-since",
                named(&SINCE, t!("all time")),
                at(&SINCE, &filters.since),
            )
            .on_choose(cx.listener(|shell, at: &usize, _, cx| {
                let since = SINCE.get(*at).copied().unwrap_or_default().to_owned();
                shell.audit_quick_filter(|filters| filters.since = since, cx);
            })),
        ))
        .child(labelled(
            t!("Source"),
            Select::new(
                "audit-source",
                named(&SOURCES, t!("any")),
                at(&SOURCES, &filters.source),
            )
            .on_choose(cx.listener(|shell, at: &usize, _, cx| {
                let source = SOURCES.get(*at).copied().unwrap_or_default().to_owned();
                shell.audit_quick_filter(|filters| filters.source = source, cx);
            })),
        ))
        .child(labelled(
            t!("Severity"),
            Select::new(
                "audit-severity",
                named(&SEVERITIES, t!("any")),
                at(&SEVERITIES, &filters.severity),
            )
            .on_choose(cx.listener(|shell, at: &usize, _, cx| {
                let severity = SEVERITIES.get(*at).copied().unwrap_or_default().to_owned();
                shell.audit_quick_filter(|filters| filters.severity = severity, cx);
            })),
        ))
}

/// Who, by the name the server took or by account.
fn who(name: Option<&str>, id: Option<u32>) -> Option<String> {
    name.map(str::to_owned)
        .or_else(|| id.map(|id| format!("#{id}")))
}

/// The colour of a severity's badge, and of a source's.
fn severity_colour(severity: &str, theme: &Theme) -> Hsla {
    match severity {
        "critical" => theme.c.bad,
        "warning" => theme.c.warn,
        "notice" => theme.c.ok,
        _ => theme.c.accent,
    }
}

fn source_colour(source: &str, theme: &Theme) -> Hsla {
    match source {
        "client" => theme.c.accent,
        "plugin" => theme.c.warn,
        _ => theme.c.muted,
    }
}

fn columns() -> Vec<Column> {
    vec![
        Column::new(t!("Time")).least(150.0),
        Column::new(t!("Severity")).least(84.0),
        Column::new(t!("Source")).least(72.0),
        Column::new(t!("Category")),
        Column::new(t!("Actor")),
        Column::new(t!("Target")),
        Column::new(t!("Channel")),
        Column::new(t!("Reason")),
    ]
}

/// The words of an entry's row.
fn words(shell: &Shell, entry: &AuditEntry) -> Vec<Cell> {
    let dash = || "-".to_owned();
    let channel = entry.channel_id.map_or_else(dash, |id| {
        shell
            .snapshot
            .channels
            .iter()
            .find(|channel| channel.id == id)
            .map_or_else(|| format!("#{id}"), |channel| channel.name.to_string())
    });
    vec![
        Cell::Text(local_time(entry.ts).into()),
        Cell::Text(SharedString::default()),
        Cell::Text(SharedString::default()),
        Cell::Text(entry.category.clone().into()),
        Cell::Text(
            who(entry.actor_name.as_deref(), entry.actor_user_id)
                .unwrap_or_else(dash)
                .into(),
        ),
        Cell::Text(
            who(entry.target_name.as_deref(), entry.target_user_id)
                .unwrap_or_else(dash)
                .into(),
        ),
        Cell::Text(channel.into()),
        Cell::Text(
            entry
                .reason
                .clone()
                .filter(|reason| !reason.is_empty())
                .map_or_else(|| t!("no reason given"), SharedString::from),
        ),
    ]
}

fn table(page: &Audit, shell: &Shell, theme: &Theme, cx: &mut Context<Shell>) -> AnyElement {
    if page.entries.is_empty() {
        return empty(
            "audit-empty",
            None,
            if page.loading {
                t!("Loading…")
            } else {
                t!("No entries. Run a search, or wait for the live tail.")
            },
            theme,
        );
    }
    let widths = Widths::measure(
        &columns(),
        page.entries.iter().map(|entry| words(shell, entry)),
        theme,
        cx,
    );
    Table::new(
        "audit-entries",
        columns(),
        &widths,
        page.entries.len(),
        cx.processor(rows),
    )
    .into_any_element()
}

/// The cells of the entries in `range`: the time opens the entry.
fn rows(
    shell: &mut Shell,
    range: std::ops::Range<usize>,
    _: &mut Window,
    cx: &mut Context<Shell>,
) -> Vec<Vec<Cell>> {
    let theme = ActiveTheme::get(cx);
    let Some(page) = shell.audit_page() else {
        return Vec::new();
    };
    let entries: Vec<AuditEntry> = page.entries.get(range.clone()).unwrap_or_default().to_vec();
    entries
        .iter()
        .zip(range)
        .map(|(entry, row)| {
            let mut cells = words(shell, entry);
            let id = entry.id;
            let selector = format!("audit-open-{row}");
            cells[0] = Cell::Own(
                div()
                    .id(("audit-open", row))
                    .debug_selector(move || selector.clone())
                    .cursor_pointer()
                    .text_size(px(12.0))
                    .text_color(theme.c.text)
                    .whitespace_nowrap()
                    .hover(gpui::Styled::underline)
                    .on_click(cx.listener(move |shell, _, _, cx| shell.audit_open(Some(id), cx)))
                    .child(local_time(entry.ts))
                    .into_any_element(),
            );
            cells[1] = Cell::Own(
                badge(
                    entry.severity.clone().into(),
                    severity_colour(&entry.severity, &theme),
                    &theme,
                )
                .into_any_element(),
            );
            cells[2] = Cell::Own(
                badge(
                    entry.source.clone().into(),
                    source_colour(&entry.source, &theme),
                    &theme,
                )
                .into_any_element(),
            );
            cells
        })
        .collect()
}

/// More, the end, and how many are loaded.
fn foot(page: &Audit, theme: &Theme, cx: &mut Context<Shell>) -> impl IntoElement + use<> {
    div()
        .mt(px(10.0))
        .flex()
        .items_center()
        .gap(px(12.0))
        .text_size(px(11.0))
        .text_color(theme.c.dim)
        .when(page.has_more, |foot| {
            foot.child(
                Button::new(
                    "audit-more",
                    if page.loading_more {
                        t!("Loading…")
                    } else {
                        t!("Load more")
                    },
                )
                .emphasis(Emphasis::Outlined)
                .size(Size::Compact)
                .disabled(page.loading_more)
                .on_click(cx.listener(|shell, _, _, cx| shell.audit_load_more(cx))),
            )
        })
        .when(!page.has_more && !page.entries.is_empty(), |foot| {
            foot.child(t!("End of results"))
        })
        .when(!page.entries.is_empty(), |foot| {
            foot.child(t!("{{count}} entries loaded", count = page.entries.len()))
        })
}

/// The entry open, all of it.
fn detail(entry: &AuditEntry, theme: &Theme, cx: &mut Context<Shell>) -> impl IntoElement + use<> {
    let line = |key: SharedString, value: String| {
        div()
            .flex()
            .gap(px(10.0))
            .text_size(px(12.0))
            .child(
                div()
                    .w(px(110.0))
                    .flex_none()
                    .text_color(theme.c.muted)
                    .child(key),
            )
            .child(div().min_w_0().child(value))
    };
    let dash = || "-".to_owned();
    // A detail that is JSON is shown laid out; one that is not is still
    // evidence, and shown as it came.
    let detail_json = entry.detail_json.clone().map(|raw| {
        serde_json::from_str::<serde_json::Value>(&raw)
            .ok()
            .and_then(|value| serde_json::to_string_pretty(&value).ok())
            .unwrap_or(raw)
    });
    div()
        .debug_selector(|| "audit-detail".to_owned())
        .mb(px(12.0))
        .child(
            Card::new()
                .px(px(16.0))
                .py(px(14.0))
                .flex()
                .flex_col()
                .gap(px(6.0))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(8.0))
                        .child(badge(
                            entry.severity.clone().into(),
                            severity_colour(&entry.severity, theme),
                            theme,
                        ))
                        .child(
                            div()
                                .flex_1()
                                .font_weight(EMPHASIS)
                                .child(entry.category.clone()),
                        )
                        .child(
                            Button::new("audit-detail-close", t!("Close"))
                                .size(Size::Compact)
                                .on_click(
                                    cx.listener(|shell, _, _, cx| shell.audit_open(None, cx)),
                                ),
                        ),
                )
                .child(line(t!("Time"), local_time(entry.ts)))
                .child(line(
                    t!("Actor"),
                    entry.actor_name.clone().unwrap_or_else(dash),
                ))
                .child(line(
                    t!("Target"),
                    entry.target_name.clone().unwrap_or_else(dash),
                ))
                .child(line(
                    t!("Channel"),
                    entry.channel_id.map_or_else(dash, |id| format!("#{id}")),
                ))
                .child(line(
                    t!("Reason"),
                    entry
                        .reason
                        .clone()
                        .unwrap_or_else(|| t!("no reason given").to_string()),
                ))
                .when_some(entry.relates_to, |card, id| {
                    card.child(line(t!("Related entry"), format!("#{id}")))
                })
                .when_some(detail_json, |card, json| {
                    card.child(
                        div()
                            .mt(px(4.0))
                            .p(px(10.0))
                            .rounded(theme.skin.radius_sm)
                            .bg(theme.c.card2)
                            .font_family(theme.skin.mono.clone())
                            .text_size(px(11.0))
                            .child(json),
                    )
                })
                .when_some(entry.entry_hash.clone(), |card, hash| {
                    card.child(
                        div()
                            .font_family(theme.skin.mono.clone())
                            .text_size(px(10.5))
                            .text_color(theme.c.dim)
                            .child(hash),
                    )
                }),
        )
}

/// The configuration half: the hash chain, and its check.
fn config(page: &Audit, theme: &Theme, cx: &mut Context<Shell>) -> AnyElement {
    let Some(facts) = page.facts else {
        return div()
            .debug_selector(|| "audit-config-unavailable".to_owned())
            .child(Banner::new(Note::Info).child(t!(
                "Audit configuration isn't available. This server may not run the audit plugin, or you may not have permission to configure it."
            )))
            .into_any_element();
    };
    let chain = &page.chain;
    let status = chain.ok.map(|ok| {
        if ok {
            (theme.c.ok, t!("verified - no tampering detected"))
        } else {
            (
                theme.c.bad,
                t!(
                    "BROKEN: {{error}}",
                    error = chain.error.clone().unwrap_or_else(|| "?".to_owned())
                ),
            )
        }
    });
    div()
        .flex()
        .flex_col()
        .gap(px(12.0))
        .child(
            div()
                .text_size(px(12.0))
                .text_color(theme.c.muted)
                .child(t!(
                    "Every part is an independent switch. Turning a part off stops new entries but never deletes history - deletion only happens through the retention policy, and every change here is itself an audit entry."
                )),
        )
        .child(
            Card::new().px(px(14.0)).py(px(12.0)).child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(px(10.0))
                    .child(div().text_size(px(12.0)).child(t!(
                        "Hash chain: {{height}} entries",
                        height = chain.height.unwrap_or(facts.chain_height)
                    )))
                    .when_some(status, |row, (colour, says)| {
                        row.child(
                            div()
                                .debug_selector(|| "audit-chain-status".to_owned())
                                .text_size(px(12.0))
                                .text_color(colour)
                                .child(says),
                        )
                    })
                    .child(div().flex_1())
                    .child(
                        Button::new(
                            "audit-verify",
                            if chain.verifying {
                                t!("Verifying…")
                            } else {
                                t!("Verify chain")
                            },
                        )
                        .emphasis(Emphasis::Outlined)
                        .size(Size::Compact)
                        .disabled(chain.verifying)
                        .on_click(cx.listener(|shell, _, _, cx| shell.audit_verify_chain(cx))),
                    ),
            ),
        )
        .into_any_element()
}
