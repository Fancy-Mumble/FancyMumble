//! Who the channel counts as its own, on its sheet: who is standing in it,
//! and, where what is said is kept sealed, who holds its key from
//! elsewhere - and, for one allowed to, the way to take that key over.

use gpui::{
    AnyElement, Context, IntoElement, ParentElement, SharedString, Styled, div, prelude::*, px,
};

use super::super::Info;
use super::super::Shell;
use super::super::kit::{Avatar, Button, Emphasis, Radio, Tone, icon};
use super::{Who, caps, state};
use crate::engine::{Action, Channel, KeyHolder, User};
use crate::rights::Right;
use crate::theme::Theme;
use crate::words::t;

/// The members card.
pub(super) fn card(
    info: &Info,
    channel: &Channel,
    who: &Who,
    theme: &Theme,
    cx: &mut Context<Shell>,
) -> AnyElement {
    let persisted = channel.history;
    let holds = |user: &User| {
        user.hash
            .as_ref()
            .is_some_and(|hash| who.holders.iter().any(|holder| &holder.hash == hash))
    };
    let counts = t!(
        "{{online}} online · {{offline}} offline",
        online = who.here.len(),
        offline = who.absent.len()
    );
    let rows = div()
        .flex()
        .flex_col()
        .mx(px(-6.0))
        .my(px(-4.0))
        .children(who.here.iter().map(|user| {
            let holder = holds(user);
            // On a sealed channel, somebody without its key is a client that
            // cannot read a word of what is kept: a fact about them.
            member(
                &Person::Here(user),
                t!("in voice"),
                holder,
                persisted && !holder,
                theme,
            )
        }))
        .children(who.absent.iter().map(|holder| {
            let meta = if holder.online {
                t!("elsewhere")
            } else {
                t!("offline")
            };
            member(&Person::Away(holder), meta, true, false, theme)
        }));
    let may_take_over = persisted && channel.rights.has(Right::KEY_OWNER);
    super::card(&t!("Members"), Some(caps(&counts, 10.0, theme)), theme)
        .debug_selector(|| "channel-sheet-members".to_owned())
        .when(who.members() == 0, |card| {
            card.child(
                div()
                    .text_size(px(12.0))
                    .text_color(theme.c.muted)
                    .child(t!("No users in this channel")),
            )
        })
        .child(rows)
        .when(may_take_over, |card| {
            card.child(takeover(channel.id, info.channel.takeover, theme, cx))
        })
        .into_any_element()
}

/// Somebody on the card.
enum Person<'a> {
    Here(&'a User),
    /// A holder of the key who is not in the room.
    Away(&'a KeyHolder),
}

/// One person the channel counts as its own.
fn member(
    person: &Person<'_>,
    meta: SharedString,
    holds_key: bool,
    legacy: bool,
    theme: &Theme,
) -> AnyElement {
    let (selector, face, dimmed) = match person {
        Person::Here(user) => (
            format!("channel-sheet-member-{}", user.session),
            Avatar::new(&user.name)
                .picture(user.avatar.as_ref())
                .size(24.0),
            false,
        ),
        Person::Away(holder) => (
            format!("channel-sheet-holder-{}", holder.hash),
            Avatar::new(&holder.name).size(24.0),
            true,
        ),
    };
    let name = match person {
        Person::Here(user) => user.name.clone(),
        Person::Away(holder) => holder.name.clone(),
    };
    let hover = theme.c.hover;
    div()
        .debug_selector(move || selector.clone())
        .flex()
        .items_center()
        .gap(px(9.0))
        .px(px(8.0))
        .py(px(5.0))
        .rounded(theme.skin.radius_md)
        .when(dimmed, |row| row.opacity(0.6))
        .hover(move |row| row.bg(hover))
        .child(face)
        .child(
            div()
                .min_w_0()
                .truncate()
                .text_size(px(12.0))
                .text_color(theme.c.text)
                .child(name),
        )
        .when(holds_key, |row| {
            row.child(
                div()
                    .debug_selector(|| "channel-sheet-key".to_owned())
                    .flex_none()
                    .child(icon("key-round", 12.0, theme.c.ok)),
            )
        })
        .when(legacy, |row| {
            row.child(
                div()
                    .debug_selector(|| "channel-sheet-legacy".to_owned())
                    .flex_none()
                    .child(icon("triangle-alert", 12.0, theme.c.warn)),
            )
        })
        .child(
            div()
                .ml_auto()
                .flex_none()
                .text_size(px(10.5))
                .text_color(theme.c.dim)
                .child(meta),
        )
        .into_any_element()
}

/// The way to take the channel's key over: a button, and once pressed the
/// two ways it can go, to confirm or call off.
fn takeover(
    channel: crate::engine::ChannelId,
    chosen: Option<bool>,
    theme: &Theme,
    cx: &mut Context<Shell>,
) -> AnyElement {
    let Some(wipe) = chosen else {
        return div()
            .mt(px(12.0))
            .child(
                Button::new("channel-takeover", t!("Reset Key Ownership"))
                    .start_icon("key-round")
                    .tone(Tone::Danger)
                    .on_click(cx.listener(|shell, _, _, cx| {
                        if let Some(sheet) = state(shell) {
                            sheet.takeover = Some(true);
                        }
                        cx.notify();
                    })),
            )
            .into_any_element();
    };
    let choose = |to: bool| {
        cx.listener(move |shell: &mut Shell, _: &gpui::ClickEvent, _, cx| {
            if let Some(sheet) = state(shell) {
                sheet.takeover = Some(to);
            }
            cx.notify();
        })
    };
    div()
        .mt(px(12.0))
        .flex()
        .flex_col()
        .gap(px(6.0))
        .child(caps(&t!("Takeover mode:"), 10.5, theme))
        .child(
            choice(
                "channel-takeover-wipe",
                wipe,
                t!("Full wipe"),
                t!("Delete all messages & take key ownership"),
                theme,
            )
            .on_click(choose(true)),
        )
        .child(
            choice(
                "channel-takeover-key",
                !wipe,
                t!("Key only"),
                t!("Take key ownership, keep messages"),
                theme,
            )
            .on_click(choose(false)),
        )
        .child(
            div()
                .flex()
                .justify_end()
                .gap(px(8.0))
                .child(
                    Button::new("channel-takeover-cancel", t!("Cancel")).on_click(cx.listener(
                        |shell, _, _, cx| {
                            if let Some(sheet) = state(shell) {
                                sheet.takeover = None;
                            }
                            cx.notify();
                        },
                    )),
                )
                .child(
                    Button::new("channel-takeover-confirm", t!("Confirm"))
                        .emphasis(Emphasis::Contained)
                        .tone(Tone::Danger)
                        .on_click(cx.listener(move |shell, _, _, cx| {
                            shell.engine.act(Action::TakeKeyOver { channel, wipe });
                            if let Some(sheet) = state(shell) {
                                sheet.takeover = None;
                            }
                            cx.notify();
                        })),
                ),
        )
        .into_any_element()
}

/// One of the two ways a takeover can go.
fn choice(
    id: &'static str,
    chosen: bool,
    label: SharedString,
    hint: SharedString,
    theme: &Theme,
) -> gpui::Stateful<gpui::Div> {
    div()
        .id(id)
        .debug_selector(move || id.to_owned())
        .flex()
        .items_start()
        .gap(px(6.0))
        .cursor_pointer()
        .child(div().pt(px(2.0)).child(Radio::new(chosen)))
        .child(
            div()
                .min_w_0()
                .child(
                    div()
                        .text_size(px(12.5))
                        .text_color(theme.c.text)
                        .child(label),
                )
                .child(
                    div()
                        .text_size(px(11.0))
                        .text_color(theme.c.muted)
                        .child(hint),
                ),
        )
}
