//! The Invites page as it is drawn: its title with the way to read the
//! list again, and the table of open invites, each with its revoke.

use std::ops::Range;

use gpui::{AnyElement, Context, IntoElement, ParentElement, Styled, Window, div, prelude::*, px};

use super::super::Shell;
use super::super::kit::table::{Cell, Column, Table};
use super::super::kit::{Button, Emphasis, Empty, PageTitle, Size, Tone};
use super::invites::{InvitesPage, cells};
use crate::words::t;

/// The table's columns, as the web UI's.
pub(super) fn columns() -> Vec<Column> {
    vec![
        Column::new(t!("Code")),
        Column::new(t!("Channel")),
        Column::new(t!("Created by")),
        Column::new(t!("Expires")),
        Column::new(t!("Uses")).end(),
        Column::new("").end().least(80.0),
    ]
}

/// The page.
pub(super) fn render(page: &InvitesPage, cx: &mut Context<Shell>) -> AnyElement {
    let refresh = Button::new("invites-refresh", t!("Refresh"))
        .emphasis(Emphasis::Outlined)
        .size(Size::Compact)
        .disabled(page.loading)
        .on_click(cx.listener(|shell, _, _, cx| shell.refresh_invites(cx)));
    let body = if page.invites.is_empty() {
        div()
            .debug_selector(|| "invites-empty".to_owned())
            .child(Empty::new(
                page.notice
                    .clone()
                    .unwrap_or_else(|| t!("No open invites.")),
            ))
            .into_any_element()
    } else {
        Table::new(
            "invites",
            columns(),
            &page.widths,
            page.invites.len(),
            cx.processor(rows),
        )
        .into_any_element()
    };
    div()
        .id("admin-invites-page")
        .flex_1()
        .min_h_0()
        .flex()
        .flex_col()
        .child(
            PageTitle::new(t!("Invites"))
                .below(20.0)
                .hint(t!(
                    "Every open invite link on this server. Who may create them, how long they last and whether they skip the password are set under Server settings → Invites."
                ))
                .action(refresh),
        )
        .child(body)
        .into_any_element()
}

/// The cells of the rows in `range`: the code in the fixed-width face, and
/// the revoke at the end.
fn rows(
    shell: &mut Shell,
    range: Range<usize>,
    _: &mut Window,
    cx: &mut Context<Shell>,
) -> Vec<Vec<Cell>> {
    let theme = crate::theme::ActiveTheme::get(cx);
    let Some(page) = shell.invites_page() else {
        return Vec::new();
    };
    range
        .filter_map(|row| {
            let invite = page.invites.get(row)?;
            let mut cells = cells(invite, shell.invite_channel(invite.channel_id));
            let code = invite.code.clone();
            cells[0] = Cell::Own(
                div()
                    .min_w_0()
                    .truncate()
                    .text_size(px(12.0))
                    .font_family(theme.skin.mono.clone())
                    .child(code.clone())
                    .into_any_element(),
            );
            cells[5] = Cell::Own(
                Button::new("invite-revoke", t!("Revoke"))
                    .keyed(format!("invite-revoke-{row}"))
                    .size(Size::Compact)
                    .tone(Tone::Danger)
                    .on_click(cx.listener(move |shell, _, _, cx| {
                        shell.revoke_invite(code.clone().into(), cx);
                    }))
                    .into_any_element(),
            );
            Some(cells)
        })
        .collect()
}
