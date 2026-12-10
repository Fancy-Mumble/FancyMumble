//! The File server page as it is drawn: whether the file server answers,
//! what the store holds and may hold, three charts of it, the calendars,
//! and the files and live documents with what can be done to them.

use std::ops::Range;

use gpui::{
    AnyElement, App, Context, Hsla, IntoElement, ParentElement, SharedString, Styled, Window, div,
    img, prelude::*, px,
};

use super::super::Shell;
use super::super::kit::table::{Cell, Column, Direction, Table, Widths};
use super::super::kit::{
    Banner, Button, Card, Dialog, Emphasis, GroupTitle, IconButton, Note, PageTitle, SearchField,
    Size, TickBox, Tone, icon,
};
use super::files::{Ask, Category, FileServer, Got, SortKey, document_key, file_key, previewable};
use super::server_parts::{empty, scrolled};
use crate::engine::{StoredDocument, StoredFile};
use crate::theme::{ActiveTheme, Theme};
use crate::ui::bytes_in_words;
use crate::ui::widgets::EMPHASIS;
use crate::words::t;

/// The columns of the files table that can be put in order, by where they
/// stand.
const SORTED: [(usize, SortKey); 8] = [
    (2, SortKey::Name),
    (3, SortKey::Type),
    (4, SortKey::Size),
    (5, SortKey::Access),
    (6, SortKey::Channel),
    (7, SortKey::Owner),
    (8, SortKey::Uploaded),
    (9, SortKey::Expires),
];

/// The page.
pub(super) fn render(
    page: &FileServer,
    shell: &Shell,
    theme: &Theme,
    cx: &mut Context<Shell>,
) -> AnyElement {
    let title = PageTitle::new(t!("File server storage")).below(20.0);
    if shell.engine.file_store().is_none() {
        return div()
            .id("admin-files-page")
            .child(title)
            .child(empty(
                "files-no-config",
                None,
                t!("The file server is not enabled on this server."),
                theme,
            ))
            .into_any_element();
    }
    let refresh = Button::new("files-refresh", t!("Refresh"))
        .emphasis(Emphasis::Outlined)
        .size(Size::Compact)
        .start_icon("refresh-cw")
        .disabled(page.loading)
        .on_click(cx.listener(|shell, _, _, cx| shell.refresh_files(cx)));
    div()
        .id("admin-files-page")
        .flex_1()
        .min_h_0()
        .flex()
        .flex_col()
        .child(title.action(refresh))
        .child(scrolled("files-body", body(page, theme, cx)))
        .into_any_element()
}

fn body(page: &FileServer, theme: &Theme, cx: &mut Context<Shell>) -> impl IntoElement + use<> {
    let (used, free, capacity, percent) = page.usage();
    let files_counted = page
        .stats
        .map_or(page.files.len() as u64, |stats| stats.file_count);
    div()
        .flex()
        .flex_col()
        .child(health(page, theme, cx))
        .when_some(page.error.clone(), |body, error| {
            body.child(
                div()
                    .debug_selector(|| "files-error".to_owned())
                    .mb(px(12.0))
                    .child(Banner::new(Note::Danger).child(format!(
                        "{}: {error}",
                        t!("Could not load files")
                    ))),
            )
        })
        .child(
            div()
                .flex()
                .flex_wrap()
                .gap(px(8.0))
                .child(stat(t!("Used"), bytes_in_words(used), Some(format!("{percent}%")), theme))
                .child(stat(t!("Free"), bytes_in_words(free), None, theme))
                .child(stat(t!("Capacity"), bytes_in_words(capacity), None, theme))
                .child(stat(t!("Files"), files_counted.to_string(), None, theme))
                .child(stat(
                    t!("Max upload"),
                    bytes_in_words(page.stats.map_or(0, |stats| stats.max_file_size_bytes)),
                    None,
                    theme,
                )),
        )
        .child(usage_bar(percent, theme))
        .when(!page.files.is_empty(), |body| body.child(charts(page, theme)))
        .child(
            GroupTitle::new(format!(
                "{} ({})",
                t!("Active calendars"),
                page.calendars.len()
            ))
            .wide(),
        )
        .child(calendars(page, theme))
        .child(toolbar(page, theme, cx))
        .child(files_table(page, cx))
        .child(
            GroupTitle::new(t!("Live documents"))
                .hint(t!(
                    "Documents are kept until removed - unlike uploaded files, they have no automatic expiry."
                ))
                .wide(),
        )
        .child(documents_table(page, cx))
}

/// Whether the file server answers, and the way to ask again.
fn health(page: &FileServer, theme: &Theme, cx: &mut Context<Shell>) -> impl IntoElement + use<> {
    let (dot, says) = match &page.health {
        Some(health) if health.ok => (
            theme.c.ok,
            t!("File server online · {{ms}} ms", ms = health.millis),
        ),
        Some(health) => (
            theme.c.dim,
            match &health.error {
                Some(why) => format!("{} - {why}", t!("File server unreachable")).into(),
                None => t!("File server unreachable"),
            },
        ),
        None => (theme.c.bad, t!("Checking file server…")),
    };
    div().mb(px(14.0)).child(
        Card::new().px(px(14.0)).py(px(10.0)).child(
            div()
                .flex()
                .items_center()
                .gap(px(8.0))
                .child(status_dot(dot))
                .child(
                    div()
                        .debug_selector(|| "files-health".to_owned())
                        .flex_1()
                        .text_size(px(11.5))
                        .child(says),
                )
                .child(
                    Button::new("files-recheck", t!("Re-check"))
                        .size(Size::Compact)
                        .disabled(page.checking)
                        .on_click(cx.listener(|shell, _, _, cx| shell.check_file_health(cx))),
                ),
        ),
    )
}

fn status_dot(color: Hsla) -> impl IntoElement {
    div().flex_none().size(px(8.0)).rounded_full().bg(color)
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

/// How full the store is, as a bar that turns red past nine tenths.
fn usage_bar(percent: u64, theme: &Theme) -> impl IntoElement + use<> {
    let fill = if percent > 90 {
        theme.c.bad
    } else {
        theme.c.accent
    };
    #[expect(clippy::cast_precision_loss, reason = "a percentage")]
    let share = percent as f32 / 100.0;
    div()
        .debug_selector(|| "files-usage".to_owned())
        .mt(px(12.0))
        .h(px(6.0))
        .rounded(theme.skin.radius_pill)
        .overflow_hidden()
        .bg(theme.c.card2)
        .child(div().h_full().w(gpui::relative(share)).bg(fill))
}

/// The three charts: the store's use, the size of each kind of file, and
/// how the files are shared.
fn charts(page: &FileServer, theme: &Theme) -> impl IntoElement + use<> {
    let (used, free, _, percent) = page.usage();
    let series = [
        theme.c.accent,
        gpui::rgb(0x8a_5cf6).into(),
        gpui::rgb(0xf0_428a).into(),
        theme.c.ok,
        theme.c.warn,
        theme.c.bad,
    ];
    let mut by_kind: Vec<(SharedString, u64, Hsla)> = Vec::new();
    for kind in Category::ALL {
        let size: u64 = page
            .files
            .iter()
            .filter(|file| Category::of(&file.mime_type) == kind)
            .map(|file| file.size_bytes)
            .sum();
        if size > 0 {
            let colour = series[by_kind.len() % series.len()];
            by_kind.push((kind.name(), size, colour));
        }
    }
    let count = |mode: &str| {
        page.files
            .iter()
            .filter(|file| file.access_mode == mode)
            .count() as u64
    };
    let usage = vec![
        (
            t!("Used"),
            used,
            if percent > 90 {
                theme.c.bad
            } else {
                theme.c.accent
            },
        ),
        (t!("Free"), free, theme.c.card2),
    ];
    let access = vec![
        (t!("Public"), count("public"), theme.c.ok),
        (t!("Password"), count("password"), theme.c.warn),
        (t!("Session"), count("session"), theme.c.accent),
    ];
    div()
        .debug_selector(|| "files-charts".to_owned())
        .mt(px(18.0))
        .flex()
        .flex_wrap()
        .gap(px(10.0))
        .child(chart(
            t!("Storage usage"),
            share_bar(&usage, true, theme),
            theme,
        ))
        .child(chart(t!("Size by type"), kind_bars(&by_kind, theme), theme))
        .child(chart(
            t!("By access mode"),
            share_bar(&access, false, theme),
            theme,
        ))
}

fn chart(title: SharedString, body: AnyElement, theme: &Theme) -> impl IntoElement {
    div().flex_1().min_w(px(240.0)).child(
        Card::new()
            .px(px(14.0))
            .py(px(12.0))
            .child(
                div()
                    .text_size(px(11.5))
                    .font_weight(EMPHASIS)
                    .mb(px(8.0))
                    .child(title),
            )
            .child(div().min_h(px(120.0)).text_color(theme.c.muted).child(body)),
    )
}

/// Parts of a whole as one bar, with what each is under it.
fn share_bar(parts: &[(SharedString, u64, Hsla)], in_bytes: bool, theme: &Theme) -> AnyElement {
    let whole: u64 = parts.iter().map(|(_, size, _)| size).sum();
    #[expect(clippy::cast_precision_loss, reason = "a share of a bar")]
    let share = |size: u64| {
        if whole == 0 {
            0.0
        } else {
            size as f32 / whole as f32
        }
    };
    div()
        .flex()
        .flex_col()
        .gap(px(10.0))
        .child(
            div()
                .h(px(18.0))
                .flex()
                .rounded(theme.skin.radius_sm)
                .overflow_hidden()
                .bg(theme.c.card2)
                .children(parts.iter().filter(|(_, size, _)| *size > 0).map(
                    |(_, size, colour)| div().h_full().w(gpui::relative(share(*size))).bg(*colour),
                )),
        )
        .child(
            div()
                .flex()
                .flex_wrap()
                .gap(px(10.0))
                .text_size(px(11.0))
                .children(parts.iter().map(|(label, size, colour)| {
                    let amount = if in_bytes {
                        bytes_in_words(*size)
                    } else {
                        size.to_string()
                    };
                    div()
                        .flex()
                        .items_center()
                        .gap(px(5.0))
                        .child(div().size(px(10.0)).rounded(px(2.0)).bg(*colour))
                        .child(format!("{label} · {amount}"))
                })),
        )
        .into_any_element()
}

/// The size of each kind of file as a bar of its own, the largest full.
fn kind_bars(kinds: &[(SharedString, u64, Hsla)], theme: &Theme) -> AnyElement {
    let most = kinds.iter().map(|(_, size, _)| *size).max().unwrap_or(0);
    #[expect(clippy::cast_precision_loss, reason = "a share of a bar")]
    let share = |size: u64| {
        if most == 0 {
            0.0
        } else {
            size as f32 / most as f32
        }
    };
    div()
        .flex()
        .flex_col()
        .gap(px(6.0))
        .text_size(px(11.0))
        .children(kinds.iter().map(|(label, size, colour)| {
            div()
                .flex()
                .items_center()
                .gap(px(8.0))
                .child(
                    div()
                        .w(px(76.0))
                        .flex_none()
                        .truncate()
                        .child(label.clone()),
                )
                .child(
                    div().flex_1().h(px(14.0)).child(
                        div()
                            .h_full()
                            .w(gpui::relative(share(*size)))
                            .rounded(theme.skin.radius_sm)
                            .bg(*colour),
                    ),
                )
                .child(div().flex_none().child(bytes_in_words(*size)))
        }))
        .into_any_element()
}

/// The calendars, each user's.
fn calendars(page: &FileServer, theme: &Theme) -> AnyElement {
    if page.calendars.is_empty() {
        return empty(
            "files-calendars-empty",
            None,
            t!("No user calendars stored yet."),
            theme,
        );
    }
    let columns = vec![
        Column::new(t!("User (server:id)")),
        Column::new(t!("Size")).end(),
        Column::new(t!("Updated")).end(),
    ];
    let rows: Vec<Vec<Cell>> = page
        .calendars
        .iter()
        .map(|calendar| {
            vec![
                Cell::Text(calendar.scope.clone().into()),
                Cell::Text(bytes_in_words(calendar.size_bytes).into()),
                Cell::Text(local_time(calendar.updated_at).into()),
            ]
        })
        .collect();
    let widths = page.widths[2].clone();
    Table::new(
        "files-calendars",
        columns,
        &widths,
        rows.len(),
        move |range, _, _| {
            rows[range]
                .iter()
                .map(|row| row.iter().map(copy_cell).collect())
                .collect()
        },
    )
    .into_any_element()
}

/// A text cell again: the calendars' rows are made once and drawn as
/// often as the table is.
fn copy_cell(cell: &Cell) -> Cell {
    match cell {
        Cell::Strong(text) => Cell::Strong(text.clone()),
        Cell::Text(text) => Cell::Text(text.clone()),
        _ => Cell::Text(SharedString::default()),
    }
}

/// The search over both lists, selecting what it leaves, and removing what
/// is selected.
fn toolbar(page: &FileServer, theme: &Theme, cx: &mut Context<Shell>) -> impl IntoElement + use<> {
    let keys = page.visible_keys();
    let selected = keys
        .iter()
        .filter(|key| page.selected.contains(*key))
        .count();
    let all = !keys.is_empty() && selected == keys.len();
    let total = keys.len();
    let tick = div()
        .id("files-select-all")
        .debug_selector(|| "files-select-all".to_owned())
        .flex()
        .items_center()
        .gap(px(6.0))
        .when(total > 0, gpui::Styled::cursor_pointer)
        .on_click(cx.listener(move |shell, _, _, cx| {
            if let Some(page) = shell.files_page_mut() {
                let keys = page.visible_keys();
                page.select(keys, !all);
            }
            cx.notify();
        }))
        // Some but not all selected shows as neither, or the next click
        // would look like it did nothing.
        .child(if selected > 0 && !all {
            div()
                .size(px(15.0))
                .rounded(theme.skin.radius_sm)
                .bg(theme.c.accent)
                .flex()
                .items_center()
                .justify_center()
                .child(icon("minus", 9.0, theme.c.on_accent))
                .into_any_element()
        } else {
            TickBox::new(all).into_any_element()
        })
        .child(
            div()
                .text_size(px(11.5))
                .child(t!("Select all ({{count}})", count = total)),
        );
    div()
        .mt(px(22.0))
        .mb(px(10.0))
        .flex()
        .flex_wrap()
        .items_center()
        .gap(px(12.0))
        .child(SearchField::new(page.search.clone()).width(260.0))
        .child(tick)
        .child(div().text_size(px(11.0)).text_color(theme.c.dim).child(t!(
            "{{files}} file(s), {{docs}} doc(s)",
            files = page.shown_files.len(),
            docs = page.shown_documents.len()
        )))
        .when(!page.selected.is_empty(), |bar| {
            bar.child(
                Button::new(
                    "files-delete-selected",
                    t!("Delete selected ({{count}})", count = page.selected.len()),
                )
                .emphasis(Emphasis::Contained)
                .tone(Tone::Danger)
                .size(Size::Compact)
                .start_icon("trash-2")
                .disabled(page.bulk_deleting)
                .on_click(cx.listener(|shell, _, _, cx| shell.ask_forget_selected(cx))),
            )
        })
}

/// The files' columns, the one they are in order by marked.
fn file_columns(sort: (SortKey, Direction)) -> Vec<Column> {
    let sorted = |at: usize, column: Column| {
        let key = SORTED
            .iter()
            .find(|(place, _)| *place == at)
            .map(|(_, key)| *key);
        column.sortable(key.filter(|key| *key == sort.0).map(|_| sort.1))
    };
    vec![
        Column::new("").least(40.0),
        Column::new(t!("Preview")).least(64.0),
        sorted(2, Column::new(t!("Name"))),
        sorted(3, Column::new(t!("Type")).least(112.0)),
        sorted(4, Column::new(t!("Size")).end()),
        sorted(5, Column::new(t!("Access")).least(96.0)),
        sorted(6, Column::new(t!("Channel"))),
        sorted(7, Column::new(t!("Owner")).least(128.0)),
        sorted(8, Column::new(t!("Uploaded"))),
        sorted(9, Column::new(t!("Expires")).least(110.0)),
        Column::new(t!("Actions")).least(84.0).end(),
    ]
}

fn document_columns() -> Vec<Column> {
    vec![
        Column::new("").least(40.0),
        Column::new(t!("Document")).least(160.0),
        Column::new(t!("Owner")).least(128.0),
        Column::new(t!("Revisions")).end(),
        Column::new(t!("Size")).end(),
        Column::new(t!("Updated")),
        Column::new(t!("Actions")).least(64.0).end(),
    ]
}

/// The words of a file's row, with nothing in the cells the page draws:
/// what the columns are measured by, and what the drawn rows start from.
fn file_words(shell: &Shell, file: &StoredFile) -> Vec<Cell> {
    vec![
        Cell::Text(SharedString::default()),
        Cell::Text(SharedString::default()),
        Cell::Strong(file.filename.clone().into()),
        Cell::Text(SharedString::default()),
        Cell::Text(bytes_in_words(file.size_bytes).into()),
        Cell::Text(SharedString::default()),
        Cell::Text(shell.channel_label(file.channel_id).into()),
        Cell::Text(SharedString::default()),
        Cell::Text(local_time(file.uploaded_at).into()),
        Cell::Text(SharedString::default()),
        Cell::Text(SharedString::default()),
    ]
}

fn document_words(document: &StoredDocument) -> Vec<Cell> {
    vec![
        Cell::Text(SharedString::default()),
        Cell::Text(SharedString::default()),
        Cell::Text(SharedString::default()),
        Cell::Text(document.revision_count.to_string().into()),
        Cell::Text(bytes_in_words(document.size_bytes).into()),
        Cell::Text(local_time(document.updated_at).into()),
        Cell::Text(SharedString::default()),
    ]
}

/// How wide the three tables' columns are, for what is shown.
pub(super) fn widths(
    shell: &Shell,
    shown: &[usize],
    shown_documents: &[usize],
    cx: &App,
) -> [Widths; 3] {
    let theme = ActiveTheme::get(cx);
    let Some(page) = shell.files_page() else {
        return Default::default();
    };
    let files = Widths::measure(
        &file_columns(page.sort),
        shown.iter().map(|&at| file_words(shell, &page.files[at])),
        &theme,
        cx,
    );
    let documents = Widths::measure(
        &document_columns(),
        shown_documents
            .iter()
            .map(|&at| document_words(&page.documents[at])),
        &theme,
        cx,
    );
    let calendars = Widths::measure(
        &[
            Column::new(t!("User (server:id)")),
            Column::new(t!("Size")).end(),
            Column::new(t!("Updated")).end(),
        ],
        page.calendars.iter().map(|calendar| {
            vec![
                Cell::Text(calendar.scope.clone().into()),
                Cell::Text(bytes_in_words(calendar.size_bytes).into()),
                Cell::Text(local_time(calendar.updated_at).into()),
            ]
        }),
        &theme,
        cx,
    );
    [files, documents, calendars]
}

fn files_table(page: &FileServer, cx: &mut Context<Shell>) -> AnyElement {
    if page.shown_files.is_empty() {
        let theme = ActiveTheme::get(cx);
        let says = if page.loading {
            t!("Loading…")
        } else if page.error.is_some() {
            t!("Could not load files")
        } else if !page.query.is_empty() {
            t!("No files match your search.")
        } else {
            t!("No files stored.")
        };
        return empty("files-empty", None, says, &theme);
    }
    Table::new(
        "files",
        file_columns(page.sort),
        &page.widths[0],
        page.shown_files.len(),
        cx.processor(file_rows),
    )
    .on_sort(cx.listener(|shell, at: &usize, _, cx| {
        if let Some((_, key)) = SORTED.iter().find(|(place, _)| place == at) {
            shell.sort_files(*key, cx);
        }
    }))
    .into_any_element()
}

fn documents_table(page: &FileServer, cx: &mut Context<Shell>) -> AnyElement {
    if page.shown_documents.is_empty() {
        let theme = ActiveTheme::get(cx);
        let says = if page.loading {
            t!("Loading…")
        } else if page.error.is_some() {
            t!("Could not load documents")
        } else if !page.query.is_empty() {
            t!("No documents match your search.")
        } else {
            t!("No documents persisted yet.")
        };
        return empty("files-documents-empty", None, says, &theme);
    }
    Table::new(
        "files-documents",
        document_columns(),
        &page.widths[1],
        page.shown_documents.len(),
        cx.processor(document_rows),
    )
    .into_any_element()
}

/// A tick box that selects `key`.
fn ticked(id: SharedString, key: String, on: bool, cx: &mut Context<Shell>) -> AnyElement {
    let selector = id.clone();
    div()
        .id(gpui::ElementId::Name(id))
        .debug_selector(move || selector.to_string())
        .cursor_pointer()
        .on_click(cx.listener(move |shell, _, _, cx| {
            if let Some(page) = shell.files_page_mut() {
                page.toggle(key.clone());
            }
            cx.notify();
        }))
        .child(TickBox::new(on))
        .into_any_element()
}

/// The cells of the files in `range`.
fn file_rows(
    shell: &mut Shell,
    range: Range<usize>,
    _: &mut Window,
    cx: &mut Context<Shell>,
) -> Vec<Vec<Cell>> {
    let theme = ActiveTheme::get(cx);
    let Some(page) = shell.files_page() else {
        return Vec::new();
    };
    let range_start = range.start;
    let files: Vec<StoredFile> = range
        .filter_map(|row| page.shown_files.get(row).map(|&at| page.files[at].clone()))
        .collect();
    let deleting = page.deleting.clone();
    let selected = page.selected.clone();
    let thumbs: Vec<Option<Got>> = files
        .iter()
        .map(|file| page.bytes.get(&file.id).cloned())
        .collect();
    let now = now_seconds();
    let first = range_start;
    files
        .iter()
        .zip(thumbs)
        .enumerate()
        .map(|(nth, (file, thumb))| {
            let row = first + nth;
            let key = file_key(&file.id);
            let mut cells = file_words(shell, file);
            cells[0] = Cell::Own(ticked(
                format!("file-select-{}", file.id).into(),
                key.clone(),
                selected.contains(&key),
                cx,
            ));
            cells[1] = Cell::Own(thumbnail(file, thumb, &theme, cx));
            cells[3] = Cell::Own(kind(file, &theme));
            cells[5] = Cell::Own(access(&file.access_mode, &theme));
            cells[7] = Cell::Own(owner(shell, file, &theme));
            cells[9] = Cell::Own(expiry(file.expires_at, now, &theme));
            cells[10] = Cell::Own(file_actions(
                row,
                file,
                deleting.as_deref() == Some(&key),
                cx,
            ));
            cells
        })
        .collect()
}

/// A picture of an image file, or its kind's icon; a click opens the
/// preview of one that has one.
fn thumbnail(
    file: &StoredFile,
    thumb: Option<Got>,
    theme: &Theme,
    cx: &mut Context<Shell>,
) -> AnyElement {
    let picture = match thumb {
        Some(Got::Picture(picture)) => Some(picture),
        _ => None,
    };
    let opens = previewable(&file.mime_type) && file.access_mode != "password";
    let id = file.id.clone();
    let selector = format!("file-thumb-{}", file.id);
    div()
        .id(gpui::ElementId::Name(selector.clone().into()))
        .debug_selector(move || selector.clone())
        .size(px(36.0))
        .flex()
        .items_center()
        .justify_center()
        .rounded(theme.skin.radius_sm)
        .overflow_hidden()
        .bg(theme.c.card2)
        .map(|thumb| match picture {
            Some(picture) => {
                thumb.child(img(picture).size_full().object_fit(gpui::ObjectFit::Cover))
            }
            None => thumb.child(icon(
                Category::of(&file.mime_type).glyph(),
                18.0,
                theme.c.muted,
            )),
        })
        .when(opens, |thumb| {
            thumb.cursor_pointer().on_click(
                cx.listener(move |shell, _, _, cx| shell.open_file_preview(id.clone(), cx)),
            )
        })
        .into_any_element()
}

fn kind(file: &StoredFile, theme: &Theme) -> AnyElement {
    let kind = Category::of(&file.mime_type);
    div()
        .flex()
        .items_center()
        .gap(px(5.0))
        .text_size(px(12.0))
        .text_color(theme.c.muted)
        .child(icon(kind.glyph(), 13.0, theme.c.muted))
        .child(kind.name())
        .into_any_element()
}

/// The file's access, edged in its colour.
fn access(mode: &str, theme: &Theme) -> AnyElement {
    let (word, tone) = match mode {
        "public" => (t!("Public"), theme.c.ok),
        "password" => (t!("Password"), theme.c.warn),
        _ => (t!("Session"), theme.c.accent),
    };
    super::server_parts::badge(word, tone, theme).into_any_element()
}

/// Who uploaded it, with whether they are connected.
fn owner(shell: &Shell, file: &StoredFile, theme: &Theme) -> AnyElement {
    let connected = shell.uploader(file);
    let online = file.uploader_online || connected.is_some();
    let name: SharedString = connected
        .map(|user| user.name.clone())
        .or_else(|| file.uploader_name.clone().map(SharedString::from))
        .or_else(|| {
            file.uploader_cert_hash
                .as_ref()
                .map(|hash| hash.chars().take(10).collect::<String>().into())
        })
        .unwrap_or_else(|| t!("Unknown"));
    div()
        .flex()
        .items_center()
        .gap(px(6.0))
        .min_w_0()
        .text_size(px(12.0))
        .child(status_dot(if online { theme.c.ok } else { theme.c.dim }))
        .child(div().truncate().child(name))
        .into_any_element()
}

/// How long until the file's lifetime ends, or that it has none.
fn expiry(at: Option<u64>, now: u64, theme: &Theme) -> AnyElement {
    let Some(at) = at else {
        return div()
            .text_size(px(12.0))
            .text_color(theme.c.dim)
            .child(t!("Never"))
            .into_any_element();
    };
    let expired = at < now;
    let left = at.saturating_sub(now);
    let (ground, ink) = if expired {
        (theme.c.bad.opacity(0.14), theme.c.bad)
    } else if left < 3_600 {
        (theme.c.warn.opacity(0.14), theme.c.warn)
    } else if left > 30 * 86_400 {
        (theme.c.ok.opacity(0.14), theme.c.ok)
    } else {
        (theme.c.warn.opacity(0.2), theme.c.text)
    };
    div()
        .px(px(5.0))
        .py(px(1.0))
        .rounded(px(4.0))
        .text_size(px(10.0))
        .whitespace_nowrap()
        .bg(ground)
        .text_color(ink)
        .child(relative(at, now))
        .into_any_element()
}

/// `at` against `now`, both in seconds, as Day.js's `fromNow` says it in
/// English, which is how the web UI shows it in every language.
fn relative(at: u64, now: u64) -> String {
    let seconds = at.abs_diff(now);
    let minutes = (seconds + 30) / 60;
    let hours = (seconds + 1_800) / 3_600;
    let days = (seconds + 43_200) / 86_400;
    let phrase = if seconds < 45 {
        "a few seconds".to_owned()
    } else if seconds < 90 {
        "a minute".to_owned()
    } else if minutes < 45 {
        format!("{minutes} minutes")
    } else if minutes < 90 {
        "an hour".to_owned()
    } else if hours < 22 {
        format!("{hours} hours")
    } else if hours < 36 {
        "a day".to_owned()
    } else if days < 26 {
        format!("{days} days")
    } else if days < 46 {
        "a month".to_owned()
    } else if days < 320 {
        format!("{} months", ((days * 10 / 30) + 5) / 10)
    } else if days < 548 {
        "a year".to_owned()
    } else {
        format!("{} years", ((days * 10 / 365) + 5) / 10)
    };
    if at >= now {
        format!("in {phrase}")
    } else {
        format!("{phrase} ago")
    }
}

/// Preview and remove.
fn file_actions(
    row: usize,
    file: &StoredFile,
    deleting: bool,
    cx: &mut Context<Shell>,
) -> AnyElement {
    let id = file.id.clone();
    let name = file.filename.clone();
    // A file shared with a password cannot be decrypted here: there is
    // nothing to preview, whatever its kind.
    let opens = previewable(&file.mime_type) && file.access_mode != "password";
    let preview_id = file.id.clone();
    let mut remove = IconButton::at("file-delete", row, "trash-2")
        .selector(format!("file-delete-{}", file.id))
        .size(26.0)
        .glyph_size(14.0)
        .tip(t!("Delete file"))
        .faded(deleting);
    if !deleting {
        remove = remove.on_click(cx.listener(move |shell, _, _, cx| {
            shell.ask_forget(
                Some(Ask::File {
                    id: id.clone(),
                    name: name.clone(),
                }),
                cx,
            );
        }));
    }
    div()
        .flex()
        .gap(px(2.0))
        .justify_end()
        .when(opens, |actions| {
            actions.child(
                IconButton::at("file-preview", row, "image")
                    .selector(format!("file-preview-{}", file.id))
                    .size(26.0)
                    .glyph_size(14.0)
                    .tip(t!("Preview"))
                    .on_click(cx.listener(move |shell, _, _, cx| {
                        shell.open_file_preview(preview_id.clone(), cx);
                    })),
            )
        })
        .child(remove)
        .into_any_element()
}

/// The cells of the documents in `range`.
fn document_rows(
    shell: &mut Shell,
    range: Range<usize>,
    _: &mut Window,
    cx: &mut Context<Shell>,
) -> Vec<Vec<Cell>> {
    let theme = ActiveTheme::get(cx);
    let Some(page) = shell.files_page() else {
        return Vec::new();
    };
    let first = range.start;
    let documents: Vec<StoredDocument> = range
        .filter_map(|row| {
            page.shown_documents
                .get(row)
                .map(|&at| page.documents[at].clone())
        })
        .collect();
    let deleting = page.deleting.clone();
    let selected = page.selected.clone();
    documents
        .iter()
        .enumerate()
        .map(|(nth, document)| {
            let key = document_key(&document.name);
            let mut cells = document_words(document);
            cells[0] = Cell::Own(ticked(
                format!("doc-select-{}", document.name).into(),
                key.clone(),
                selected.contains(&key),
                cx,
            ));
            cells[1] = Cell::Own(
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.0))
                    .min_w_0()
                    .text_size(px(12.0))
                    .child(icon("file-text", 13.0, theme.c.muted))
                    .child(
                        div()
                            .truncate()
                            .font_weight(gpui::FontWeight::MEDIUM)
                            .child(SharedString::from(document.name.clone())),
                    )
                    .into_any_element(),
            );
            cells[2] = Cell::Own(document_owner(shell, document, &theme));
            let name = document.name.clone();
            let busy = deleting.as_deref() == Some(&key);
            let mut remove = IconButton::at("doc-delete", first + nth, "trash-2")
                .selector(format!("doc-delete-{}", document.name))
                .size(26.0)
                .glyph_size(14.0)
                .tip(t!("Delete document"))
                .faded(busy);
            if !busy {
                remove = remove.on_click(cx.listener(move |shell, _, _, cx| {
                    shell.ask_forget(Some(Ask::Document { name: name.clone() }), cx);
                }));
            }
            cells[6] = Cell::Own(remove.into_any_element());
            cells
        })
        .collect()
}

fn document_owner(shell: &Shell, document: &StoredDocument, theme: &Theme) -> AnyElement {
    let connected = shell.document_owner(document);
    let name = connected
        .map(|user| user.name.clone())
        .or_else(|| document.owner_name.clone().map(SharedString::from));
    let Some(name) = name else {
        return div()
            .text_size(px(12.0))
            .text_color(theme.c.dim)
            .child(t!("Unknown"))
            .into_any_element();
    };
    div()
        .flex()
        .items_center()
        .gap(px(6.0))
        .min_w_0()
        .text_size(px(12.0))
        .child(status_dot(if connected.is_some() {
            theme.c.ok
        } else {
            theme.c.dim
        }))
        .child(div().truncate().child(name))
        .into_any_element()
}

/// What the page has open over the window: the question before a removal,
/// why one failed, or a file's preview.
pub(super) fn dialog(
    page: &FileServer,
    theme: &Theme,
    cx: &mut Context<Shell>,
) -> Option<AnyElement> {
    if let Some(ask) = page.asking.as_ref() {
        return Some(confirm(ask, cx));
    }
    if let Some(failed) = page.failed.clone() {
        return Some(
            Dialog::new("files-failed")
                .w(px(444.0))
                .gap(px(14.0))
                .p(px(22.0))
                .title(t!("Delete failed"))
                .on_dismiss(cx.listener(|shell, _, _, cx| {
                    if let Some(page) = shell.files_page_mut() {
                        page.failed = None;
                    }
                    cx.notify();
                }))
                .child(div().text_size(px(12.5)).child(failed))
                .child(
                    div().flex().justify_end().child(
                        Button::new("files-failed-close", t!("Close"))
                            .emphasis(Emphasis::Contained)
                            .on_click(cx.listener(|shell, _, _, cx| {
                                if let Some(page) = shell.files_page_mut() {
                                    page.failed = None;
                                }
                                cx.notify();
                            })),
                    ),
                )
                .into_any_element(),
        );
    }
    let id = page.preview.as_ref()?;
    let file = page.file(id)?;
    Some(preview(file, page.bytes.get(id), theme, cx))
}

fn confirm(ask: &Ask, cx: &mut Context<Shell>) -> AnyElement {
    let (title, says) = match ask {
        Ask::File { name, .. } => (
            t!("Delete file"),
            t!(
                "Delete \"{{name}}\" from the server? This cannot be undone.",
                name = name
            ),
        ),
        Ask::Document { name } => (
            t!("Delete document"),
            t!(
                "Delete document \"{{name}}\"? This removes all its revisions and cannot be undone.",
                name = name
            ),
        ),
        Ask::Selected { files, documents } => (
            t!("Delete selected"),
            t!(
                "Delete {{files}} file(s) and {{docs}} document(s)? This cannot be undone.",
                files = files.len(),
                docs = documents.len()
            ),
        ),
    };
    Dialog::new("files-confirm")
        .w(px(444.0))
        .gap(px(14.0))
        .p(px(22.0))
        .title(title.clone())
        .on_dismiss(cx.listener(|shell, _, _, cx| shell.ask_forget(None, cx)))
        .child(div().text_size(px(12.5)).child(says))
        .child(
            div()
                .flex()
                .items_center()
                .justify_end()
                .gap(px(8.0))
                .child(
                    Button::new("files-confirm-cancel", t!("Cancel"))
                        .on_click(cx.listener(|shell, _, _, cx| shell.ask_forget(None, cx))),
                )
                .child(
                    Button::new("files-confirm-delete", title)
                        .emphasis(Emphasis::Contained)
                        .tone(Tone::Danger)
                        .on_click(cx.listener(|shell, _, _, cx| shell.confirm_forget(cx))),
                ),
        )
        .into_any_element()
}

/// A file shown as it is: a picture, or its words. What this view cannot
/// play or lay out says so.
fn preview(
    file: &StoredFile,
    got: Option<&Got>,
    theme: &Theme,
    cx: &mut Context<Shell>,
) -> AnyElement {
    let message = |says: SharedString| {
        div()
            .p(px(24.0))
            .text_size(px(12.5))
            .text_color(theme.c.muted)
            .child(says)
            .into_any_element()
    };
    let kind = Category::of(&file.mime_type);
    let body = match got {
        Some(Got::Picture(picture)) if kind == Category::Image => div()
            .max_h(px(560.0))
            .flex()
            .justify_center()
            .child(
                img(picture.clone())
                    .max_w_full()
                    .max_h(px(560.0))
                    .object_fit(gpui::ObjectFit::Contain),
            )
            .into_any_element(),
        Some(Got::Text(text)) => div()
            .id("file-preview-text")
            .debug_selector(|| "file-preview-text".to_owned())
            .max_h(px(560.0))
            .overflow_y_scroll()
            .p(px(12.0))
            .rounded(theme.skin.radius_sm)
            .bg(theme.c.card2)
            .font_family(theme.skin.mono.clone())
            .text_size(px(11.5))
            .whitespace_normal()
            .child(text.clone())
            .into_any_element(),
        Some(Got::Failed(why)) => message(format!("{}: {why}", t!("Preview failed")).into()),
        Some(Got::Waiting) => message(t!("Loading preview…")),
        _ if kind == Category::Image || file.mime_type.starts_with("text/") => {
            message(t!("Loading preview…"))
        }
        _ => message(t!("No inline preview for this type.")),
    };
    Dialog::new("file-preview")
        .w(px(720.0))
        .gap(px(12.0))
        .p(px(18.0))
        .on_dismiss(cx.listener(|shell, _, _, cx| shell.close_file_preview(cx)))
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(10.0))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .font_weight(EMPHASIS)
                        .child(SharedString::from(file.filename.clone())),
                )
                .child(
                    div()
                        .text_size(px(11.0))
                        .text_color(theme.c.dim)
                        .child(bytes_in_words(file.size_bytes)),
                )
                .child(
                    IconButton::new("file-preview-close", "x")
                        .size(26.0)
                        .glyph_size(16.0)
                        .tip(t!("Close"))
                        .on_click(cx.listener(|shell, _, _, cx| shell.close_file_preview(cx))),
                ),
        )
        .child(body)
        .into_any_element()
}

/// `at_ms` in the reader's zone, the date as they chose to read dates.
pub(super) fn local_time(at_ms: u64) -> String {
    use chrono::TimeZone as _;
    let Some(at) = i64::try_from(at_ms)
        .ok()
        .and_then(|at| chrono::Local.timestamp_millis_opt(at).single())
    else {
        return String::new();
    };
    let date = crate::formats::current()
        .date
        .write(at.date_naive(), crate::words::spoken());
    format!("{date}, {}", at.format("%H:%M:%S"))
}

fn now_seconds() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |since| since.as_secs())
}

#[cfg(test)]
mod tests {
    use super::relative;

    #[test]
    fn a_lifetime_is_said_as_day_js_says_it() {
        let now = 1_000_000_000;
        assert_eq!(relative(now + 10, now), "in a few seconds");
        assert_eq!(relative(now + 3 * 86_400, now), "in 3 days");
        assert_eq!(relative(now + 40 * 86_400, now), "in a month");
        assert_eq!(relative(now - 2 * 3_600, now), "2 hours ago");
        assert_eq!(relative(now + 2 * 365 * 86_400, now), "in 2 years");
    }
}
