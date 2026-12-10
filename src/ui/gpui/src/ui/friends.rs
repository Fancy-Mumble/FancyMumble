//! Friends: the people the user keeps, whatever server they were met on.
//!
//! A friend is a certificate's hash, which is who somebody is on every
//! server, with the name they had and the server they were on when they
//! were added. The list is the view's own and is remembered with its
//! settings; whether a friend is here is read from who is on the server
//! showing.
//!
//! Like the web UI's Friends screen it takes the channel column's place,
//! and the conversation beside it is the one a friend's row opens: a
//! double click on anybody, in the channel tree or the members, comes here
//! with the conversation with them open.

use gpui::{Context, IntoElement, ParentElement, SharedString, Styled, div, prelude::*, px};

use super::Shell;
use super::kit::{Avatar, IconButton, Tone};
use super::widgets::{EMPHASIS, label};
use crate::engine::{Conversation, Session, User};
use crate::store::Friend;
use crate::theme::Theme;

/// The friends, and whether their list is showing.
#[derive(Default)]
pub(super) struct Friends {
    pub open: bool,
    pub kept: Vec<Friend>,
    /// Who was last clicked once, and when: the card that click opens
    /// lands under the pointer, so the second press of a double click
    /// reaches the card instead of the row, and is read from there.
    pub clicked: Option<(Session, std::time::Instant)>,
}

/// How soon after a click on somebody a second press on their card is
/// the rest of a double click.
const DOUBLE_CLICK: std::time::Duration = std::time::Duration::from_millis(500);

impl Shell {
    /// Whether whoever has this certificate is kept as a friend.
    pub(super) fn is_friend(&self, hash: &str) -> bool {
        self.panels
            .friends
            .kept
            .iter()
            .any(|friend| friend.hash == hash)
    }

    /// Keep whoever is on `session` as a friend, or stop keeping them.
    pub(super) fn set_friend(&mut self, session: Session, keep: bool, cx: &mut Context<Self>) {
        let Some((hash, name)) = self
            .snapshot
            .users
            .iter()
            .find(|user| user.session == session)
            .and_then(|user| Some((user.hash.clone()?, user.name.clone())))
        else {
            return;
        };
        self.forget_friend(&hash);
        let says = if keep {
            format!("{name} is now a friend")
        } else {
            format!("{name} is no longer a friend")
        };
        self.toast(says, super::toasts::Kind::Done, cx);
        if keep {
            let server = self
                .snapshot
                .sessions
                .iter()
                .find(|session| session.active)
                .map(|session| session.name.to_string())
                .unwrap_or_default();
            self.panels.friends.kept.push(Friend {
                hash: hash.to_string(),
                name: name.to_string(),
                server,
            });
        }
        self.remember_settings(cx);
        cx.notify();
    }

    fn forget_friend(&mut self, hash: &str) {
        self.panels
            .friends
            .kept
            .retain(|friend| friend.hash != hash);
    }

    /// The Friends screen, with the conversation with `session` open
    /// beside the list: what a double click on somebody does.
    pub(super) fn open_friend_chat(&mut self, session: Session, cx: &mut Context<Self>) {
        if self.snapshot.own_session == Some(session) {
            return;
        }
        // The first click of the two kept their card; the conversation is
        // where this one goes instead.
        self.info = None;
        self.panels.friends.open = true;
        self.open_conversation(Conversation::Direct(session), cx);
    }

    /// A click on somebody's row: the second of a double click goes to
    /// Friends, the first is remembered for their card to finish.
    pub(super) fn clicked_user(
        &mut self,
        session: Session,
        count: usize,
        cx: &mut Context<Self>,
    ) -> bool {
        if count >= 2 {
            self.open_friend_chat(session, cx);
            return true;
        }
        self.panels.friends.clicked = Some((session, std::time::Instant::now()));
        false
    }

    /// A press on `session`'s card: the second press of a double click on
    /// their row, when the card that opened under the pointer takes it.
    pub(super) fn pressed_card(
        &mut self,
        session: Session,
        count: usize,
        cx: &mut Context<Self>,
    ) -> bool {
        let fresh = self
            .panels
            .friends
            .clicked
            .take()
            .is_some_and(|(who, at)| who == session && at.elapsed() <= DOUBLE_CLICK);
        if count >= 2 && fresh {
            self.open_friend_chat(session, cx);
            return true;
        }
        false
    }

    /// Those on the server showing who are written to without being kept:
    /// the one whose conversation is open, and any whose messages wait.
    fn messaged(&self) -> Vec<&User> {
        let open = match self.open {
            Some(Conversation::Direct(session)) => Some(session),
            _ => None,
        };
        self.snapshot
            .users
            .iter()
            .filter(|user| self.snapshot.own_session != Some(user.session))
            .filter(|user| open == Some(user.session) || user.unread > 0)
            .filter(|user| !user.hash.as_ref().is_some_and(|hash| self.is_friend(hash)))
            .collect()
    }

    /// The session a friend is on, on the server showing, if they are.
    fn friend_here(&self, friend: &Friend) -> Option<Session> {
        self.snapshot
            .users
            .iter()
            .find(|user| {
                user.hash
                    .as_ref()
                    .is_some_and(|hash| hash.as_ref() == friend.hash)
            })
            .map(|user| user.session)
    }
}

/// The column, in the channel column's place: the friends, then the
/// others there are conversations with.
pub(super) fn render(shell: &Shell, theme: &Theme, cx: &mut Context<Shell>) -> impl IntoElement {
    let kept = &shell.panels.friends.kept;
    let messaged = shell.messaged();
    let friends = if kept.is_empty() {
        div()
            .debug_selector(|| "friends-none".to_owned())
            .px(px(10.0))
            .text_size(px(12.5))
            .text_color(theme.c.muted)
            .child("Nobody yet. Add somebody from their menu, on a server you are both on.")
            .into_any_element()
    } else {
        div()
            .flex()
            .flex_col()
            .gap(px(2.0))
            .children(
                kept.iter()
                    .enumerate()
                    .map(|(at, friend)| row(shell, at, friend, theme, cx)),
            )
            .into_any_element()
    };
    div()
        .debug_selector(|| "friends-column".to_owned())
        .flex_none()
        .w(theme.skin.column_width)
        .h_full()
        .flex()
        .flex_col()
        .bg(theme.c.panel)
        .border_r_1()
        .border_color(theme.c.line)
        .child(
            div()
                .flex_none()
                .flex()
                .items_center()
                .px(px(14.0))
                .pt(px(14.0))
                .pb(px(8.0))
                .child(
                    div()
                        .flex_1()
                        .text_size(px(15.0))
                        .font_weight(gpui::FontWeight::SEMIBOLD)
                        .child("Friends"),
                )
                .child(
                    IconButton::new("friends-close", "x")
                        .tip("Back to the channels")
                        .tone(Tone::Dim)
                        .on_click(cx.listener(|shell, _, _, cx| {
                            shell.panels.friends.open = false;
                            cx.notify();
                        })),
                ),
        )
        .child(
            div()
                .id("friends-list")
                .flex_1()
                .min_h_0()
                .overflow_y_scroll()
                .flex()
                .flex_col()
                .gap(px(4.0))
                .px(px(8.0))
                .pb(px(10.0))
                .child(friends)
                .when(!messaged.is_empty(), |list| {
                    list.child(heading("Messages", theme)).children(
                        messaged
                            .into_iter()
                            .map(|user| messaged_row(shell, user, theme, cx)),
                    )
                }),
        )
}

fn heading(text: &str, theme: &Theme) -> impl IntoElement + use<> {
    div()
        .px(px(10.0))
        .pt(px(10.0))
        .pb(px(4.0))
        .text_size(px(11.0))
        .font_weight(EMPHASIS)
        .text_color(theme.c.muted)
        .child(label(text, theme))
}

/// A row's frame: who, a line under the name, marked while theirs is the
/// conversation open, and opening it on a click while they are here.
fn frame(
    shell: &Shell,
    id: gpui::ElementId,
    selector: String,
    (name, picture, about): (SharedString, Option<&std::sync::Arc<gpui::Image>>, String),
    here: Option<Session>,
    theme: &Theme,
    cx: &mut Context<Shell>,
) -> gpui::Stateful<gpui::Div> {
    let open = here.is_some_and(|session| shell.open == Some(Conversation::Direct(session)));
    let hover = theme.c.hover;
    div()
        .id(id)
        .debug_selector(move || selector.clone())
        .flex()
        .items_center()
        .gap(px(10.0))
        .px(px(10.0))
        .py(px(7.0))
        .rounded(theme.skin.radius_md)
        .when(open, |row| row.bg(theme.c.accent_soft))
        .when_some(here, |row, session| {
            row.cursor_pointer()
                .when(!open, |row| row.hover(move |style| style.bg(hover)))
                .on_click(cx.listener(move |shell, _, _, cx| {
                    shell.open_conversation(Conversation::Direct(session), cx);
                }))
        })
        .child(
            Avatar::new(&name)
                .picture(picture)
                .size(30.0)
                .status(Some(if here.is_some() {
                    theme.c.ok
                } else {
                    theme.c.dim
                })),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .child(div().truncate().font_weight(EMPHASIS).child(name))
                .child(
                    div()
                        .truncate()
                        .text_size(px(11.5))
                        .text_color(theme.c.muted)
                        .child(about),
                ),
        )
}

/// One friend: who, whether they are here, and the way to stop keeping
/// them. A click on one who is here opens the conversation with them.
fn row(
    shell: &Shell,
    at: usize,
    friend: &Friend,
    theme: &Theme,
    cx: &mut Context<Shell>,
) -> impl IntoElement + use<> {
    let here = shell.friend_here(friend);
    let live = here.and_then(|session| shell.snapshot.users.iter().find(|u| u.session == session));
    let name: SharedString =
        live.map_or_else(|| friend.name.clone().into(), |user| user.name.clone());
    let about = if here.is_some() {
        "here now".to_owned()
    } else if friend.server.is_empty() {
        "not here".to_owned()
    } else {
        format!("not here · met on {}", friend.server)
    };
    let hash = friend.hash.clone();
    frame(
        shell,
        ("friend", at).into(),
        format!("friend-{at}"),
        (name, live.and_then(|user| user.avatar.as_ref()), about),
        here,
        theme,
        cx,
    )
    .child(
        IconButton::at("friend-remove", at, "x")
            .tip("Remove from friends")
            .tone(Tone::Dim)
            .on_click(cx.listener(move |shell, _, _, cx| {
                shell.forget_friend(&hash);
                shell.remember_settings(cx);
                cx.notify();
                // Not also a click on the row.
                cx.stop_propagation();
            })),
    )
}

/// Somebody written to who is not kept as a friend.
fn messaged_row(
    shell: &Shell,
    user: &User,
    theme: &Theme,
    cx: &mut Context<Shell>,
) -> impl IntoElement + use<> {
    let session = user.session;
    let about = if user.unread > 0 {
        format!("{} unread", user.unread)
    } else {
        "here now".to_owned()
    };
    frame(
        shell,
        ("messaged", session as usize).into(),
        format!("messaged-{session}"),
        (user.name.clone(), user.avatar.as_ref(), about),
        Some(session),
        theme,
        cx,
    )
}
