//! The sheet of everything the server knows of somebody, as the web UI's
//! Nebula `UserInfoSheet` draws it: who they are and where, their client,
//! and live how well their connection is going; for an administrator, also
//! where they connect from, the groups they are in, their devices, the bans
//! on record against them and what may be done about them.
//!
//! The profile card is what is opened to see who somebody is; this is what
//! is opened to see how they are connected. Rows the server sends only to
//! an administrator are marked as such, and rows it did not send are left
//! out: what the server does not say, the sheet does not claim. An
//! administrator can press the badge that says so to read the sheet as a
//! member is given it.
//!
//! Left out against the web UI: the map of where an address is. This
//! client asks no service where anybody is (see the Privacy page).

mod charts;
pub(crate) mod model;

use std::collections::VecDeque;
use std::time::Duration;

use gpui::{
    AnyElement, Context, Div, Hsla, IntoElement, ParentElement, SharedString, Styled, Window, div,
    linear_color_stop, linear_gradient, prelude::*, px,
};
use mumble_tauri_lib::engine_api::{PacketCounts, UserStats};

use super::kit::{Avatar, Chip, ChipTone, Dialog, ScrollArea, frame_radius, icon};
use super::menu::{Item, Over};
use super::widgets::EMPHASIS;
use super::{Info, Shell};
use crate::engine::{Acl, Ban, Listing, Subject, User};
use crate::rights::Right;
use crate::theme::Theme;
use crate::words::t;
use model::{BanNote, Sample, WINDOW};

/// How often the figures are asked for again while the sheet is open.
const POLL: Duration = Duration::from_secs(1);

/// From how wide a window on the sheet stands its two sides abreast.
const WIDE_FROM: f32 = 1040.0;

/// What the sheet keeps while it is open, beside what every card keeps.
#[derive(Default)]
pub(super) struct Live {
    /// What the server last said it measured.
    stats: Option<UserStats>,
    /// The readings the charts draw, oldest first.
    pub(super) samples: VecDeque<Sample>,
    /// An administrator reading the sheet as a member is given it.
    pub(super) as_member: bool,
    /// The server's ban list, for an administrator who may read it.
    pub(super) bans: Option<Vec<Ban>>,
    /// The root's groups they are in, for an administrator.
    groups: Option<Vec<SharedString>>,
    /// The address last looked up, and the name the resolver had for it.
    resolved: Option<(String, Option<SharedString>)>,
    /// Asking again, once a second; stops when the sheet is put away.
    poll: Option<gpui::Task<()>>,
}

impl Shell {
    /// The sheet was opened on somebody: ask for what an administrator's
    /// rows need, and go on asking for the figures while it stays.
    pub(super) fn watch_user_sheet(&mut self, cx: &mut Context<Self>) {
        let Some(Subject::User(session)) = self
            .info
            .as_ref()
            .filter(|info| info.sheet)
            .map(|info| info.subject)
        else {
            return;
        };
        let root = self.root_rights();
        let account = self
            .snapshot
            .users
            .iter()
            .find(|user| user.session == session)
            .and_then(|user| user.account);
        if root.has(Right::BAN) {
            self.engine.list(Listing::Bans);
        }
        if root.has(Right::WRITE) && account.is_some() {
            self.engine.request_acl(0);
        }
        let poll = cx.spawn(async move |shell, cx| {
            loop {
                cx.background_executor().timer(POLL).await;
                if shell
                    .update(cx, |shell, _| shell.engine.watch_stats(session))
                    .is_err()
                {
                    break;
                }
            }
        });
        if let Some(info) = self.info.as_mut() {
            info.live.poll = Some(poll);
        }
    }

    /// What the server measured of somebody arrived: kept for their sheet,
    /// if it is open on them, as the latest figures and one more reading.
    pub(super) fn take_stats(&mut self, stats: UserStats, cx: &mut Context<Self>) {
        let subject = Subject::User(stats.session);
        let Some(info) = self
            .info
            .as_mut()
            .filter(|info| info.sheet && info.subject == subject)
        else {
            return;
        };
        model::keep(&mut info.live.samples, model::sample_of(&stats));
        let address = stats.address.clone();
        info.live.stats = Some(stats);
        if let Some(address) = address {
            self.resolve(address, cx);
        }
    }

    /// Ask the resolver for the name of `address`, once, and not in
    /// streamer mode: the lookup is what would say the address aloud.
    fn resolve(&mut self, address: String, cx: &mut Context<Self>) {
        let streamer = self.panels.settings.streamer;
        let Some(live) = self.info.as_mut().map(|info| &mut info.live) else {
            return;
        };
        let asked = live
            .resolved
            .as_ref()
            .is_some_and(|(was, _)| *was == address);
        if streamer || asked {
            return;
        }
        live.resolved = Some((address.clone(), None));
        if !model::worth_resolving(&address) {
            return;
        }
        let Ok(ip) = address.parse::<std::net::IpAddr>() else {
            return;
        };
        // The lookup blocks: off the view's thread.
        let lookup = cx.background_executor().spawn(async move {
            dns_lookup::lookup_addr(&ip)
                .ok()
                .filter(|name| name.parse::<std::net::IpAddr>().is_err())
        });
        cx.spawn(async move |shell, cx| {
            let Some(name) = lookup.await else {
                return;
            };
            let _ = shell.update(cx, |shell, cx| {
                let live = shell.info.as_mut().map(|info| &mut info.live);
                if let Some((was, found)) = live.and_then(|live| live.resolved.as_mut())
                    && *was == address
                {
                    *found = Some(name.into());
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// The server's ban list arrived: the open sheet counts those against
    /// its person.
    pub(super) fn sheet_takes_bans(&mut self, bans: &[Ban]) {
        if let Some(info) = self.info.as_mut().filter(|info| info.sheet) {
            info.live.bans = Some(bans.to_vec());
        }
    }

    /// A channel's rules arrived: the root's say which groups the open
    /// sheet's person is in.
    pub(super) fn sheet_takes_acl(&mut self, acl: &Acl) {
        if acl.channel != 0 {
            return;
        }
        let Some(info) = self.info.as_mut().filter(|info| info.sheet) else {
            return;
        };
        let Subject::User(session) = info.subject else {
            return;
        };
        let account = self
            .snapshot
            .users
            .iter()
            .find(|user| user.session == session)
            .and_then(|user| user.account);
        if let Some(account) = account {
            info.live.groups = Some(model::groups_of(acl, account));
        }
    }

    /// An address as it may be shown: starred out in streamer mode, as the
    /// web UI's `maskSensitive` does.
    fn shown_address(&self, address: &str) -> SharedString {
        if self.panels.settings.streamer {
            "*".repeat(address.chars().count().min(12)).into()
        } else {
            address.to_owned().into()
        }
    }

    /// The time of day `ms` ago, on the clock the conversation reads.
    fn time_ago(&self, ago_secs: u32) -> String {
        let format = self.panels.settings.format;
        let clock = super::widgets::Clock {
            zone: if format.convert_to_local_time {
                self.zone
            } else {
                super::widgets::Zone::Utc
            },
            hours: format
                .hours
                .in_force(crate::formats::system_uses_24h(), crate::words::spoken()),
        };
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |since| {
                u64::try_from(since.as_millis()).unwrap_or(u64::MAX)
            });
        clock.read(Some(now.saturating_sub(u64::from(ago_secs) * 1000)))
    }
}

/// Everything the sheet is drawn from, gathered once.
struct Seen<'a> {
    user: &'a User,
    /// The figures as this viewer is shown them.
    stats: Option<UserStats>,
    /// Shown what an administrator is shown, badge and all.
    admin: bool,
    /// May be an administrator here, previewing or not: whose badge is a
    /// switch.
    may_admin: bool,
    channel: Option<SharedString>,
    moderation: Vec<Item>,
    bans: Option<(usize, BanNote)>,
    groups: Vec<SharedString>,
    reverse: Option<SharedString>,
}

impl<'a> Seen<'a> {
    fn gather(shell: &'a Shell, info: &Info, user: &'a User) -> Self {
        let live = &info.live;
        let root = shell.root_rights();
        let may_admin = root.has(Right::WRITE);
        let admin = may_admin && !live.as_member;
        let own = shell.snapshot.own_session == Some(user.session);
        let stats = live.stats.as_ref().map(|stats| {
            if may_admin && !admin {
                model::as_member(stats, own)
            } else {
                stats.clone()
            }
        });
        let moderation = if own || (may_admin && !admin) {
            Vec::new()
        } else {
            let over = Over::of(user, &shell.snapshot.channels);
            let own_channel = shell.snapshot.current_channel;
            super::menu::moderation_items(user, own_channel, over)
        };
        let address = stats.as_ref().and_then(|stats| stats.address.clone());
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |since| {
                i64::try_from(since.as_secs()).unwrap_or(i64::MAX)
            });
        let bans = live
            .bans
            .as_ref()
            .filter(|_| admin && root.has(Right::BAN))
            .and_then(|bans| {
                model::bans_against(bans, user.hash.as_deref(), address.as_deref(), now)
            });
        let reverse = live
            .resolved
            .as_ref()
            .filter(|(was, _)| address.as_ref() == Some(was))
            .and_then(|(_, name)| name.clone());
        Self {
            user,
            stats,
            admin,
            may_admin,
            channel: shell
                .snapshot
                .channels
                .iter()
                .find(|channel| channel.id == user.channel)
                .map(|channel| channel.name.clone()),
            moderation,
            bans,
            groups: live.groups.clone().filter(|_| admin).unwrap_or_default(),
            reverse: reverse.filter(|_| !shell.panels.settings.streamer),
        }
    }
}

/// The sheet over a veil; `None` while a question or the mover it opened
/// is over it, which would otherwise be drawn under it.
pub(super) fn render(
    shell: &Shell,
    info: &Info,
    theme: &Theme,
    window: &Window,
    cx: &mut Context<Shell>,
) -> Option<AnyElement> {
    if shell.prompt.is_some() || shell.panels.mover.is_some() {
        return None;
    }
    let Subject::User(session) = info.subject else {
        return None;
    };
    // Somebody who left has nothing left to measure: their name, and the
    // way out.
    let Some(user) = shell.snapshot.users.iter().find(|u| u.session == session) else {
        return Some(super::menu::render_info(shell, info, theme, cx).into_any_element());
    };
    let seen = Seen::gather(shell, info, user);
    let viewport = window.viewport_size();
    let wide = f32::from(viewport.width) >= WIDE_FROM;
    let width: f32 = if wide { 900.0 } else { 560.0 };
    let width = width.min(f32::from(viewport.width) - 32.0).max(320.0);
    let high = (f32::from(viewport.height) - 64.0).clamp(320.0, 860.0);

    let (first, second) = sides(shell, info, &seen, wide, theme, cx);
    let body = match second {
        Some(second) if wide => div()
            .flex()
            .gap(px(12.0))
            .items_start()
            .child(side(first).flex_1().min_w_0())
            .child(side(second).flex_1().min_w_0()),
        Some(second) => side(first).child(side(second)),
        None => side(first),
    };
    Some(
        Dialog::new("info")
            .w(px(width))
            .max_h(px(high))
            .on_dismiss(cx.listener(|shell, _, _, cx| {
                shell.info = None;
                cx.notify();
            }))
            .child(head(shell, info, &seen, theme, cx))
            .child(ScrollArea::div(
                "user-sheet-body",
                div()
                    .id("user-sheet-body")
                    .debug_selector(|| "user-sheet".to_owned())
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .px(px(22.0))
                    .pb(px(22.0))
                    .child(body),
            ))
            .into_any_element(),
    )
}

/// A column of cards.
fn side(cards: Vec<AnyElement>) -> Div {
    div().flex().flex_col().gap(px(12.0)).children(cards)
}

/// The banner and who is on the sheet, which stay while the rest scrolls.
fn head(
    shell: &Shell,
    info: &Info,
    seen: &Seen<'_>,
    theme: &Theme,
    cx: &mut Context<Shell>,
) -> impl IntoElement + use<> {
    /// The face, and the frame that sets it off from the banner.
    const FACE: f32 = 56.0;
    const FRAME: f32 = 3.0;
    let user = seen.user;
    let profile = info.profile.as_ref();
    div()
        .debug_selector(|| "profile-head".to_owned())
        .flex_none()
        .relative()
        .child(
            div()
                .relative()
                .h(px(96.0))
                .rounded_t(theme.skin.radius_xl)
                .overflow_hidden()
                .bg(profile
                    .and_then(|profile| profile.banner_color)
                    .unwrap_or(theme.c.accent_soft))
                .when_some(info.banner.clone(), |banner, picture| {
                    banner.child(
                        gpui::img(crate::pictures::shown(
                            &picture,
                            crate::pictures::Fit::Sheet,
                        ))
                        .size_full()
                        .object_fit(gpui::ObjectFit::Cover),
                    )
                })
                // The name stands half on the banner: its foot fades into
                // the sheet, so a light picture does not swallow it.
                .child(
                    div()
                        .absolute()
                        .left_0()
                        .right_0()
                        .bottom_0()
                        .h(px(44.0))
                        .bg(linear_gradient(
                            180.0,
                            linear_color_stop(theme.c.bg0.opacity(0.0), 0.0),
                            linear_color_stop(theme.c.bg0.opacity(0.82), 1.0),
                        )),
                ),
        )
        .child(chrome(seen, theme, cx))
        .child(
            div()
                .relative()
                .mt(px(-26.0))
                .px(px(22.0))
                .pb(px(14.0))
                .flex()
                .items_end()
                .gap(px(12.0))
                .child(
                    div()
                        .flex_none()
                        .p(px(FRAME))
                        .rounded(frame_radius(FACE, FRAME, theme))
                        .bg(theme.c.bg0)
                        .child(
                            Avatar::new(&user.name)
                                .picture(user.avatar.as_ref())
                                .size(FACE)
                                .talking(shell.talking.contains(&user.session)),
                        ),
                )
                .child(who(shell, info, seen, theme)),
        )
}

/// The ink of what stands on the banner, and the glass under it.
const ON_BANNER: Hsla = Hsla {
    h: 0.0,
    s: 0.0,
    l: 1.0,
    a: 1.0,
};
const BANNER_GLASS: Hsla = Hsla {
    h: 0.0,
    s: 0.0,
    l: 0.0,
    a: 0.38,
};

/// What stands on the banner's corner: the badge that says whose view
/// this is, which an administrator can press, and the way out.
fn chrome(seen: &Seen<'_>, theme: &Theme, cx: &mut Context<Shell>) -> Div {
    let badge = seen.may_admin.then(|| {
        div()
            .id("sheet-view-as")
            .debug_selector(|| "sheet-view-as".to_owned())
            .px(px(10.0))
            .py(px(4.0))
            .rounded(theme.skin.radius_md)
            .bg(BANNER_GLASS)
            .text_size(px(11.0))
            .font_weight(EMPHASIS)
            .text_color(ON_BANNER)
            .cursor_pointer()
            .opacity(if seen.admin { 1.0 } else { 0.8 })
            .hover(|style| style.opacity(1.0))
            .on_click(cx.listener(|shell, _, _, cx| {
                if let Some(info) = shell.info.as_mut() {
                    info.live.as_member = !info.live.as_member;
                }
                cx.notify();
            }))
            .child(if seen.admin {
                t!("Viewing as admin")
            } else {
                t!("Viewing as user")
            })
    });
    let close = div()
        .id("info-close")
        .debug_selector(|| "info-close".to_owned())
        .size(px(26.0))
        .flex()
        .items_center()
        .justify_center()
        .rounded_full()
        .bg(BANNER_GLASS)
        .cursor_pointer()
        .on_click(cx.listener(|shell, _, _, cx| {
            shell.info = None;
            cx.notify();
        }))
        .child(icon("x", 12.0, ON_BANNER));
    div()
        .absolute()
        .top(px(12.0))
        .right(px(12.0))
        .flex()
        .items_center()
        .gap(px(8.0))
        .children(badge)
        .child(close)
}

/// Their name as their profile sets it, what they say of themselves, and
/// where they are and since when.
fn who(shell: &Shell, info: &Info, seen: &Seen<'_>, theme: &Theme) -> Div {
    let user = seen.user;
    let profile = info.profile.as_ref();
    let name_color = profile
        .and_then(|profile| profile.name_color)
        .or_else(|| shell.role_color(user))
        .unwrap_or(theme.c.text);
    let muted = user.muted || user.server_muted || user.deafened || user.server_deafened;
    // What they say of themselves in a line, where their profile says it.
    let line: Vec<&str> = profile
        .into_iter()
        .flat_map(|profile| [profile.pronouns.as_deref(), profile.status.as_deref()])
        .flatten()
        .collect();
    let line = (!line.is_empty()).then(|| line.join(" · "));
    let presence = match &seen.channel {
        Some(channel) => t!("In voice · #{{channel}}", channel = channel),
        None => t!("Connected"),
    };
    let online = seen
        .stats
        .as_ref()
        .and_then(|stats| stats.online_secs)
        .map(model::duration);
    let name = div()
        .truncate()
        .text_size(px(18.0))
        .font_weight(if profile.is_some_and(|profile| !profile.name_bold) {
            gpui::FontWeight::MEDIUM
        } else {
            gpui::FontWeight::BOLD
        })
        .when(
            profile.is_some_and(|profile| profile.name_italic),
            Styled::italic,
        )
        .text_color(name_color)
        .child(user.name.clone());
    let priority = user.priority.then(|| {
        Chip::new(ChipTone::Accent)
            .child(icon("radio", 10.0, theme.c.accent_text))
            .child(t!("PRIORITY"))
    });
    let line = line.map(|line| {
        div()
            .debug_selector(|| "profile-line".to_owned())
            .truncate()
            .text_size(px(12.5))
            .text_color(theme.c.muted)
            .child(line)
    });
    let online = online.map(|online| {
        div()
            .ml(px(6.0))
            .text_size(px(12.0))
            .text_color(theme.c.accent)
            .child(online)
    });
    let dot = div()
        .size(px(8.0))
        .rounded_full()
        .bg(if muted { theme.c.warn } else { theme.c.ok });
    div()
        .min_w_0()
        .pb(px(2.0))
        .flex()
        .flex_col()
        .gap(px(4.0))
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(8.0))
                .child(name)
                .children(priority),
        )
        .children(line)
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(6.0))
                .child(dot)
                .child(
                    div()
                        .text_size(px(12.0))
                        .text_color(theme.c.muted)
                        .child(presence),
                )
                .children(online),
        )
}

/// The cards of the sheet's two sides: the person and their connection,
/// and how well it is going and what may be done about it. No second side
/// where there is nothing for it.
fn sides(
    shell: &Shell,
    info: &Info,
    seen: &Seen<'_>,
    wide: bool,
    theme: &Theme,
    cx: &mut Context<Shell>,
) -> (Vec<AnyElement>, Option<Vec<AnyElement>>) {
    let user = seen.user;
    let stats = seen.stats.as_ref();
    let mut first = Vec::new();
    if info.body.as_ref().is_some_and(|body| !body.is_empty()) {
        first.push(
            card(&t!("About Me"), None, theme)
                .debug_selector(|| "sheet-about".to_owned())
                .text_size(px(12.5))
                .child(super::menu::info_body(info, theme))
                .into_any_element(),
        );
    }

    let mut session = card(&t!("Session"), None, theme)
        .debug_selector(|| "sheet-session".to_owned())
        .child(fact(t!("Session"), user.session.to_string(), theme))
        .when_some(seen.channel.clone(), |card, channel| {
            card.child(fact(t!("Channel"), format!("#{channel}"), theme))
        })
        .child(fact(
            t!("Registered"),
            match user.account {
                Some(id) => t!("Yes · id {{id}}", id = id),
                None => t!("No"),
            },
            theme,
        ));
    if let Some(online) = stats.and_then(|stats| stats.online_secs) {
        session = session.child(fact(t!("Joined"), shell.time_ago(online), theme));
    }
    if let Some(idle) = stats.and_then(|stats| stats.idle_secs) {
        session = session.child(fact(t!("Idle"), model::duration(idle), theme));
    }
    let client = stats.map(|stats| {
        card(&t!("Client"), None, theme)
            .debug_selector(|| "sheet-client".to_owned())
            .children(client_facts(stats, theme))
    });
    first.push(match client {
        // Abreast where the sheet is one column, and one under the other
        // where it is half of a wide one.
        Some(client) if !wide => div()
            .flex()
            .gap(px(12.0))
            .child(session.flex_1().min_w_0())
            .child(client.flex_1().min_w_0())
            .into_any_element(),
        Some(client) => {
            side(vec![session.into_any_element(), client.into_any_element()]).into_any_element()
        }
        None => session.into_any_element(),
    });

    if let Some(address) = stats.and_then(|stats| stats.address.as_deref()) {
        first.push(
            card(&t!("Network & location"), Some(admin_only()), theme)
                .debug_selector(|| "sheet-network".to_owned())
                .child(mono_fact(
                    t!("Address"),
                    shell.shown_address(address),
                    theme,
                ))
                .when_some(seen.reverse.clone(), |card, name| {
                    card.child(mono_fact(t!("Reverse DNS"), name, theme))
                })
                .when(!seen.groups.is_empty(), |card| {
                    card.child(fact(t!("Groups"), seen.groups.join(", "), theme))
                })
                .into_any_element(),
        );
    }

    if let Some(stats) = stats.filter(|stats| !stats.devices.is_empty()) {
        first.push(devices(shell, &stats.devices, theme).into_any_element());
    }

    let mut second = Vec::new();
    if let Some(stats) = stats {
        second.push(quality(stats, &info.live.samples, theme).into_any_element());
    }
    if !seen.moderation.is_empty() || seen.bans.is_some() {
        second.push(moderation(seen, theme, cx).into_any_element());
    }
    (first, (!second.is_empty()).then_some(second))
}

/// One of the sheet's blocks: a raised card with a tracked-out title, and
/// a chip beside it if it says something more.
fn card(title: &str, chip: Option<AnyElement>, theme: &Theme) -> Div {
    div()
        .px(px(16.0))
        .py(px(14.0))
        .rounded(theme.skin.radius_lg)
        .bg(theme.c.card)
        .border_1()
        .border_color(theme.c.line)
        .flex()
        .flex_col()
        .child(
            div()
                .mb(px(10.0))
                .flex()
                .items_center()
                .gap(px(10.0))
                .child(caps(title.to_uppercase(), 10.5, theme))
                .children(chip),
        )
}

/// A caption in capitals, tracked out.
fn caps(text: impl Into<SharedString>, size: f32, theme: &Theme) -> Div {
    div()
        .text_size(px(size))
        .font_weight(EMPHASIS)
        .text_color(theme.c.dim)
        .child(text.into())
}

/// The chip that marks what only an administrator is told.
fn admin_only() -> AnyElement {
    Chip::new(ChipTone::Accent)
        .child(t!("ADMIN ONLY"))
        .into_any_element()
}

/// What a fact's value is drawn in, beside its colour.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Ink {
    Plain,
    Mono,
    Ok,
    Warn,
    Muted,
}

/// A name on the left, its value on the right.
fn fact(name: SharedString, value: impl Into<SharedString>, theme: &Theme) -> Div {
    inked_fact(name, value.into(), Ink::Plain, theme)
}

fn mono_fact(name: SharedString, value: impl Into<SharedString>, theme: &Theme) -> Div {
    inked_fact(name, value.into(), Ink::Mono, theme)
}

fn inked_fact(name: SharedString, value: SharedString, ink: Ink, theme: &Theme) -> Div {
    let colour = match ink {
        Ink::Plain | Ink::Mono => theme.c.text,
        Ink::Ok => theme.c.ok,
        Ink::Warn => theme.c.warn,
        Ink::Muted => theme.c.muted,
    };
    div()
        .py(px(3.0))
        .flex()
        .items_baseline()
        .gap(px(16.0))
        .child(
            div()
                .flex_none()
                .text_size(px(12.0))
                .text_color(theme.c.muted)
                .child(name),
        )
        .child(
            div()
                .ml_auto()
                .min_w_0()
                .text_right()
                .text_color(colour)
                .map(|value| match ink {
                    Ink::Mono => value
                        .text_size(px(11.5))
                        .font_family(theme.skin.mono.clone()),
                    _ => value.text_size(px(12.0)),
                })
                .child(value),
        )
}

/// The client: its version, its system, its certificate and its codec.
fn client_facts(stats: &UserStats, theme: &Theme) -> Vec<Div> {
    let mut facts = Vec::new();
    if let Some(version) = &stats.version {
        facts.push(fact(t!("Version"), version.clone(), theme));
    }
    if let Some(os) = &stats.os {
        facts.push(fact(t!("OS"), os.clone(), theme));
    }
    // Not told is not weak: the server keeps it from everybody but an
    // administrator and the person themselves.
    let (certificate, ink) = match stats.strong_certificate {
        None => (t!("Not reported"), Ink::Muted),
        Some(true) => (t!("Strong"), Ink::Ok),
        Some(false) => (t!("Weak / None"), Ink::Warn),
    };
    facts.push(inked_fact(t!("Certificate"), certificate, ink, theme));
    let (opus, ink) = match stats.opus {
        None => (t!("Not reported"), Ink::Muted),
        Some(true) => (t!("Yes"), Ink::Plain),
        Some(false) => (t!("No"), Ink::Plain),
    };
    facts.push(inked_fact(t!("Opus"), opus, ink, theme));
    facts
}

/// A round trip in milliseconds, to a tenth.
fn ms(us: u32) -> SharedString {
    t!("{{value}} ms", value = format!("{:.1}", model::ms(us)))
}

/// The round trips each way and the packets, as tables.
fn tables(stats: &UserStats, theme: &Theme) -> Vec<Div> {
    let mut tables = vec![table(
        &["", &t!("Packets"), &t!("Avg Ping"), &t!("Deviation")],
        vec![
            vec![
                t!("TCP"),
                stats.tcp.packets.to_string().into(),
                ms(stats.tcp.average_us),
                ms(stats.tcp.deviation_us),
            ],
            vec![
                t!("UDP"),
                stats.udp.packets.to_string().into(),
                ms(stats.udp.average_us),
                ms(stats.udp.deviation_us),
            ],
        ],
        theme,
    )];
    let row = |name: SharedString, counts: PacketCounts| {
        let mut row = vec![name];
        row.extend(
            [counts.good, counts.late, counts.lost, counts.resync]
                .map(|count| SharedString::from(count.to_string())),
        );
        row
    };
    let rows: Vec<Vec<SharedString>> = [
        stats.from_client.map(|counts| row(t!("Inbound"), counts)),
        stats.from_server.map(|counts| row(t!("Outbound"), counts)),
    ]
    .into_iter()
    .flatten()
    .collect();
    if !rows.is_empty() {
        tables.push(table(
            &["", &t!("Good"), &t!("Late"), &t!("Lost"), &t!("Resync")],
            rows,
            theme,
        ));
    }
    tables
}

/// Figures under a head, the first column named and the rest to the right.
fn table(head: &[&str], rows: Vec<Vec<SharedString>>, theme: &Theme) -> Div {
    let line = |cells: Vec<SharedString>, heading: bool| {
        div().flex().children(
            cells
                .into_iter()
                .enumerate()
                .map(move |(at, text)| cell(text, at == 0, heading, theme)),
        )
    };
    div()
        .mt(px(14.0))
        .flex()
        .flex_col()
        .child(line(
            head.iter()
                .map(|cell| SharedString::from((*cell).to_owned()))
                .collect(),
            true,
        ))
        .children(rows.into_iter().map(|row| line(row, false)))
}

/// One cell of a table: the first of its row names it, the rest are
/// figures; a heading's in faint capitals.
fn cell(text: SharedString, first: bool, heading: bool, theme: &Theme) -> Div {
    let cell = if first {
        div().flex_1().min_w_0()
    } else {
        div().w(px(68.0)).flex_none().text_right()
    };
    if heading {
        return cell
            .pb(px(6.0))
            .text_size(px(10.0))
            .font_weight(EMPHASIS)
            .text_color(theme.c.dim)
            .child(SharedString::from(text.to_uppercase()));
    }
    cell.py(px(4.0))
        .text_size(px(12.0))
        .text_color(if first { theme.c.muted } else { theme.c.text })
        .child(text)
}

/// How well the connection is going: the round trips charted over the last
/// 45 seconds, bandwidth and loss as strips, the figures as tables.
fn quality(stats: &UserStats, samples: &VecDeque<Sample>, theme: &Theme) -> Div {
    let latest = samples.back();
    let rate = stats.bandwidth.map(model::bandwidth);
    let loss = latest.and_then(|sample| sample.loss);
    let widths: Vec<Option<f32>> = samples
        .iter()
        .map(|sample| sample.bandwidth.map(model::rate))
        .collect();
    let losses: Vec<Option<f32>> = samples.iter().map(|sample| sample.loss).collect();
    let live = Chip::new(ChipTone::Ok)
        .child(div().size(px(5.0)).rounded_full().bg(theme.c.ok))
        .child(t!("LIVE"))
        .into_any_element();
    let latest_udp = latest.map_or_else(unknown, |sample| {
        t!("{{value}} ms", value = format!("{:.1}", sample.udp_ms))
    });
    card(&t!("Connection quality"), Some(live), theme)
        .debug_selector(|| "sheet-quality".to_owned())
        .child(
            div()
                .mb(px(6.0))
                .flex()
                .items_center()
                .gap(px(12.0))
                .child(caps(
                    t!("Round-trip · last {{seconds}} s", seconds = WINDOW).to_uppercase(),
                    10.0,
                    theme,
                ))
                .child(legend(theme.c.accent, t!("UDP"), false, theme))
                .child(legend(theme.c.text, t!("TCP"), true, theme))
                .child(
                    div()
                        .ml_auto()
                        .text_size(px(12.5))
                        .font_weight(EMPHASIS)
                        .child(latest_udp),
                ),
        )
        .child(charts::round_trips(samples, theme))
        .child(
            div()
                .mt(px(14.0))
                .flex()
                .gap(px(16.0))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .child(figure_head(
                            &t!("Bandwidth"),
                            rate.clone().map_or_else(unknown, Into::into),
                            theme,
                        ))
                        .child(charts::strip(&widths, theme.c.accent, theme)),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .debug_selector(|| "sheet-loss".to_owned())
                        .child(figure_head(
                            &t!("Packet Loss"),
                            loss.map_or_else(unknown, |loss| {
                                t!("{{value}}%", value = format!("{loss:.2}"))
                            }),
                            theme,
                        ))
                        .child(charts::strip(&losses, theme.c.warn, theme)),
                ),
        )
        .children(tables(stats, theme))
        .child(figures(stats, rate, theme))
}

/// What a figure the server did not give reads as.
fn unknown() -> SharedString {
    t!("—")
}

/// A chart's key: a short stroke as the line is drawn, and what it is.
fn legend(ink: Hsla, name: SharedString, dashed: bool, theme: &Theme) -> Div {
    let faded = Hsla { a: 0.75, ..ink };
    let mark = div().w(px(12.0)).h(px(2.0));
    let mark = if dashed {
        mark.flex()
            .gap(px(2.0))
            .child(div().w(px(5.0)).h_full().bg(faded))
            .child(div().w(px(5.0)).h_full().bg(faded))
    } else {
        mark.bg(ink)
    };
    div().flex().items_center().gap(px(4.0)).child(mark).child(
        div()
            .text_size(px(10.5))
            .text_color(theme.c.dim)
            .child(name),
    )
}

/// The head of a small chart: what it is, and its latest figure.
fn figure_head(name: &str, value: SharedString, theme: &Theme) -> Div {
    div()
        .mb(px(6.0))
        .flex()
        .items_center()
        .child(caps(name.to_uppercase(), 10.0, theme))
        .child(
            div()
                .ml_auto()
                .text_size(px(12.5))
                .font_weight(EMPHASIS)
                .child(value),
        )
}

/// The figures under a rule at the foot of the quality card.
fn figures(stats: &UserStats, rate: Option<String>, theme: &Theme) -> Div {
    let figure = |name: SharedString, value: SharedString| {
        div()
            .flex()
            .flex_col()
            .gap(px(2.0))
            .child(
                div()
                    .text_size(px(11.0))
                    .text_color(theme.c.muted)
                    .child(name),
            )
            .child(
                div()
                    .text_size(px(14.0))
                    .font_weight(gpui::FontWeight::BOLD)
                    .child(value),
            )
    };
    let codec = match stats.opus {
        None => t!("Not reported"),
        Some(true) => t!("Opus 48 kHz"),
        Some(false) => t!("CELT"),
    };
    div()
        .mt(px(14.0))
        .pt(px(12.0))
        .border_t_1()
        .border_color(theme.c.line)
        .flex()
        .gap(px(24.0))
        .child(figure(
            t!("Bandwidth"),
            rate.map_or_else(unknown, Into::into),
        ))
        .child(figure(t!("Codec"), codec))
        .when_some(stats.online_secs, |figures, online| {
            figures.child(figure(t!("Online"), model::duration(online).into()))
        })
}

/// The devices an account is on at once, each with what is known of its
/// connection; told only to an administrator, and only for more than one.
fn devices(shell: &Shell, devices: &[UserStats], theme: &Theme) -> Div {
    card(&t!("Devices"), Some(admin_only()), theme)
        .debug_selector(|| "info-devices".to_owned())
        .gap(px(12.0))
        .children(devices.iter().map(|device| {
            let session = device.session;
            let name = device
                .device_name
                .as_deref()
                .map(str::trim)
                .filter(|name| !name.is_empty())
                .map_or_else(
                    || t!("Device {{session}}", session = session),
                    |name| name.to_owned().into(),
                );
            div()
                .debug_selector(move || format!("info-device-{session}"))
                .flex()
                .flex_col()
                .child(
                    div()
                        .mb(px(4.0))
                        .text_size(px(12.5))
                        .font_weight(EMPHASIS)
                        .child(name),
                )
                .child(fact(t!("Session"), session.to_string(), theme))
                .when_some(device.address.as_deref(), |entry, address| {
                    entry.child(mono_fact(
                        t!("Address"),
                        shell.shown_address(address),
                        theme,
                    ))
                })
                .when_some(device.online_secs, |entry, online| {
                    entry.child(fact(t!("Online"), model::duration(online), theme))
                })
                .when_some(device.idle_secs, |entry, idle| {
                    entry.child(fact(t!("Idle"), model::duration(idle), theme))
                })
                .children(client_facts(device, theme))
                .children(tables(device, theme))
        }))
}

/// What may be done about somebody, and the bans already on record.
fn moderation(seen: &Seen<'_>, theme: &Theme, cx: &mut Context<Shell>) -> Div {
    let bans = match &seen.bans {
        None => t!("None"),
        Some((count, note)) => {
            let note = match note {
                BanNote::OnRecord => t!("on record"),
                BanNote::Permanent => t!("permanent"),
                BanNote::Expired(date) => t!("expired {{date}}", date = date),
                BanNote::Expires(date) => t!("expires {{date}}", date = date),
            };
            t!("{{count}} · {{note}}", count = count, note = note)
        }
    };
    let buttons = seen.moderation.iter().enumerate().map(|(at, item)| {
        let command = item.command.clone();
        let slug: String = item
            .name
            .chars()
            .filter_map(|c| match c {
                c if c.is_ascii_alphanumeric() => Some(c.to_ascii_lowercase()),
                ' ' => Some('-'),
                _ => None,
            })
            .collect();
        let (ink, edge, ground) = if item.danger {
            (
                theme.c.bad,
                Hsla {
                    a: 0.53,
                    ..theme.c.bad
                },
                gpui::transparent_black(),
            )
        } else {
            (theme.c.text, theme.c.line2, theme.c.card2)
        };
        let hover = theme.c.hover;
        div()
            .id(("sheet-action", at))
            .debug_selector(move || format!("sheet-{slug}"))
            .h(px(30.0))
            .px(px(14.0))
            .flex()
            .items_center()
            .gap(px(6.0))
            .rounded(theme.skin.radius_md)
            .border_1()
            .border_color(edge)
            .bg(ground)
            .text_size(px(12.0))
            .font_weight(EMPHASIS)
            .text_color(ink)
            .cursor_pointer()
            .hover(move |style| style.bg(hover))
            .when(item.ticked, |button| button.child(icon("check", 12.0, ink)))
            .on_click(cx.listener(move |shell, _, window, cx| {
                shell.run(command.clone(), window, cx);
            }))
            .child(item.name.clone())
    });
    card(&t!("Moderation"), Some(admin_only()), theme)
        .debug_selector(|| "sheet-moderation".to_owned())
        .child(fact(t!("Prior bans"), bans, theme))
        .when(!seen.moderation.is_empty(), |card| {
            card.child(
                div()
                    .mt(px(12.0))
                    .flex()
                    .flex_wrap()
                    .gap(px(8.0))
                    .children(buttons),
            )
        })
}
