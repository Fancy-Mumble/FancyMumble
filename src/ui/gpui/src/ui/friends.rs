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

use gpui::{
    Context, Entity, IntoElement, ParentElement, SharedString, Styled, Subscription, div,
    prelude::*, px,
};

use super::Shell;
use super::kit::{Avatar, IconButton, Tone};
use super::text_input::TextInput;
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
    /// The field narrowing the list, made the first time it shows.
    pub search: Option<Search>,
    /// Where the user was when Friends opened: the server, and the
    /// conversation on it. Closing Friends goes back there.
    pub back: Option<(Option<SharedString>, Option<Conversation>)>,
    /// The conversation to open once the server gone back to is showing.
    pub returning: Option<Conversation>,
}

/// The field narrowing the list, and the shell's watch on it.
pub(super) struct Search {
    field: Entity<TextInput>,
    _watch: Subscription,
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
        self.show_friends(cx);
        self.open_conversation(Conversation::Direct(session), cx);
    }

    /// Show Friends in the channel column's place.
    pub(super) fn show_friends(&mut self, cx: &mut Context<Self>) {
        if !self.panels.friends.open {
            self.panels.friends.back = Some((self.active_session.clone(), self.open));
        }
        self.panels.friends.open = true;
        if self.panels.friends.search.is_none() {
            let field = cx.new(|cx| TextInput::new(crate::words::t!("Search friends"), cx));
            let watch = cx.subscribe(&field, |_, _, _: &super::text_input::InputEvent, cx| {
                cx.notify();
            });
            self.panels.friends.search = Some(Search {
                field,
                _watch: watch,
            });
        }
        cx.notify();
    }

    /// Put Friends away and go back to the server and the conversation
    /// that were showing when it opened, where they still are.
    pub(super) fn close_friends(&mut self, cx: &mut Context<Self>) {
        self.panels.friends.open = false;
        if let Some((server, conversation)) = self.panels.friends.back.take() {
            let other = server
                .filter(|id| self.active_session.as_ref() != Some(id))
                .filter(|id| {
                    self.snapshot
                        .sessions
                        .iter()
                        .any(|session| session.id == *id)
                });
            match (other, conversation) {
                (Some(id), conversation) => {
                    self.panels.friends.returning = conversation;
                    self.engine.activate_session(&id);
                }
                (None, Some(conversation)) => self.go_back_to(conversation, cx),
                (None, None) => {}
            }
        }
        cx.notify();
    }

    /// Open `conversation` again, if its channel or person is still here.
    pub(super) fn go_back_to(&mut self, conversation: Conversation, cx: &mut Context<Self>) {
        let there = match conversation {
            Conversation::Channel(id) => self.snapshot.channels.iter().any(|c| c.id == id),
            Conversation::Direct(session) => self
                .snapshot
                .users
                .iter()
                .any(|user| user.session == session),
        };
        if there {
            self.open_conversation(conversation, cx);
        }
    }

    /// What the list is narrowed to, lowercased; empty for everybody.
    fn friends_wanted(&self, cx: &gpui::App) -> String {
        self.panels
            .friends
            .search
            .as_ref()
            .map(|search| search.field.read(cx).text().trim().to_lowercase())
            .unwrap_or_default()
    }

    /// Whether `friend`'s server is one the user is on.
    fn friend_server_on(&self, friend: &Friend) -> bool {
        self.snapshot
            .sessions
            .iter()
            .any(|session| !session.connecting && session.name.as_ref() == friend.server)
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
    let wanted = shell.friends_wanted(cx);
    let matches = |name: &str| wanted.is_empty() || name.to_lowercase().contains(&wanted);
    let messaged: Vec<&User> = shell
        .messaged()
        .into_iter()
        .filter(|user| matches(&user.name))
        .collect();
    let friends = kept_list(shell, &matches, theme, cx);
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
                            shell.close_friends(cx);
                            cx.notify();
                        })),
                ),
        )
        .children(shell.panels.friends.search.as_ref().map(|search| {
            div()
                .flex_none()
                .px(px(12.0))
                .pb(px(8.0))
                .child(search_box(&search.field, theme))
        }))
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
        // The server showing stays in reach, as under the channels.
        .child(super::sidebar::dock(shell, theme, cx))
}

/// The friends kept whose names match, under the server each was met on.
fn kept_list(
    shell: &Shell,
    matches: &dyn Fn(&str) -> bool,
    theme: &Theme,
    cx: &mut Context<Shell>,
) -> gpui::AnyElement {
    let kept = &shell.panels.friends.kept;
    // Under the server each was met on, in the order the servers were
    // first met; their place in `kept` is what names their row.
    let mut groups: Vec<(&str, Vec<(usize, &Friend)>)> = Vec::new();
    for (at, friend) in kept.iter().enumerate() {
        if !matches(&friend.name) {
            continue;
        }
        match groups
            .iter_mut()
            .find(|(server, _)| *server == friend.server)
        {
            Some((_, members)) => members.push((at, friend)),
            None => groups.push((&friend.server, vec![(at, friend)])),
        }
    }
    if groups.is_empty() {
        div()
            .debug_selector(|| "friends-none".to_owned())
            .px(px(10.0))
            .text_size(px(12.5))
            .text_color(theme.c.muted)
            .child(if kept.is_empty() {
                "Nobody yet. Add somebody from their menu, on a server you are both on."
            } else {
                "No friend by that name."
            })
            .into_any_element()
    } else {
        let mut rows = Vec::new();
        for (server, members) in groups {
            let title = if server.is_empty() {
                "Elsewhere"
            } else {
                server
            };
            rows.push(group_heading(title, members.len(), theme));
            for (at, friend) in members {
                rows.push(row(shell, at, friend, theme, cx).into_any_element());
            }
        }
        div()
            .flex()
            .flex_col()
            .gap(px(2.0))
            .children(rows)
            .into_any_element()
    }
}

/// The field narrowing the list, shaped as the channel column's.
fn search_box(field: &Entity<TextInput>, theme: &Theme) -> impl IntoElement + use<> {
    let finish = super::kit::Finish::new(theme.c.input, Some(theme.c.line2));
    div()
        .debug_selector(|| "friends-search".to_owned())
        .h(px(40.0))
        .flex()
        .items_center()
        .gap(px(8.0))
        .px(px(14.0))
        .map(|box_| {
            super::kit::shaped(
                box_,
                crate::theme::Kind::Plate,
                finish,
                theme.skin.radius_lg,
                theme,
            )
        })
        .text_size(px(12.5))
        .child(super::widgets::icon("search", 12.0, theme.c.dim).mt(px(-1.0)))
        .child(field.clone())
}

/// The heading over the friends met on one server, with how many.
fn group_heading(server: &str, count: usize, theme: &Theme) -> gpui::AnyElement {
    super::kit::section_heading(server, Some(count), theme).unwrap_or_else(|| {
        div()
            .flex()
            .items_center()
            .gap(px(6.0))
            .px(px(10.0))
            .pt(px(10.0))
            .pb(px(4.0))
            .text_size(px(11.0))
            .font_weight(EMPHASIS)
            .text_color(theme.c.muted)
            .child(label(server, theme))
            .child(div().text_color(theme.c.dim).child(count.to_string()))
            .into_any_element()
    })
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
        "here now"
    } else if !friend.server.is_empty() && !shell.friend_server_on(friend) {
        "Server not connected"
    } else {
        "not here"
    }
    .to_owned();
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
