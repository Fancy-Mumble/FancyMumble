//! What a channel is, on the sheet the web UI's `ChannelInfoSheet` draws
//! for it: its banner, its icon and name across the banner's lower edge,
//! and under them the cards that say what it holds and who is in it - and,
//! for one allowed to, the same sheet turned to changing it.

mod dev;
mod edit;
mod members;

use std::sync::Arc;

use gpui::{
    AnyElement, Context, Div, Hsla, IntoElement, ParentElement, SharedString, Styled, Window, div,
    linear_color_stop, linear_gradient, prelude::*, px,
};
use serde::{Deserialize, Serialize};

use super::kit::{Corner, Dialog, IconButton, Variant, icon, user_tint};
use super::widgets::EMPHASIS;
use super::{Info, Shell, Subject};
use crate::engine::{Channel, Conversation, KeyHolder, User};
use crate::rights::Right;
use crate::theme::Theme;
use crate::words::t;

pub(super) use edit::Editing;

/// The marker a channel's look is written behind, at the head of its
/// description, where a client that does not know it never shows it.
const PREFIX: &str = "<!--FANCYCHAN:";
const SUFFIX: &str = "-->";

/// How tall the banner is, and the side of the icon hanging from it.
const BANNER: f32 = 96.0;
const TILE: f32 = 56.0;
/// The window's colour the icon is framed in, as wide as the web UI's ring.
const RING: f32 = 3.0;
/// From how wide a window the sheet spreads to two columns of cards, as
/// the web UI's `WIDE_SHEET`.
const WIDE_FROM: f32 = 1000.0;

/// What a channel says about its own look, as it is drawn: an icon, and a
/// banner that is a picture, a colour or neither. Only pictures carried
/// inside the description are read; nothing in it is fetched.
#[derive(Clone, Default)]
pub(super) struct Look {
    pub icon: Option<Arc<gpui::Image>>,
    pub banner: Option<Arc<gpui::Image>>,
    pub banner_color: Option<Hsla>,
}

/// The look as the description writes it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(default)]
struct Raw {
    #[serde(skip_serializing_if = "Option::is_none")]
    icon: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    banner: Option<RawBanner>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(default)]
struct RawBanner {
    #[serde(skip_serializing_if = "Option::is_none")]
    color: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    image: Option<String>,
}

/// The look as it is written out, its version first.
#[derive(Serialize)]
struct Written<'a> {
    v: u8,
    #[serde(flatten)]
    raw: &'a Raw,
}

impl Raw {
    /// Whether it sets anything a sheet could draw.
    fn is_set(&self) -> bool {
        self.icon.is_some()
            || self
                .banner
                .as_ref()
                .is_some_and(|banner| banner.image.is_some() || banner.color.is_some())
    }

    /// Without anything that would be fetched from elsewhere: somebody
    /// else's look, like somebody else's profile, carries its pictures.
    fn carried(mut self) -> Self {
        let carried = |source: &mut Option<String>| {
            if source
                .as_deref()
                .is_some_and(|source| !source.starts_with("data:"))
            {
                *source = None;
            }
        };
        carried(&mut self.icon);
        if let Some(banner) = &mut self.banner {
            carried(&mut banner.image);
        }
        self
    }
}

/// `description` as the look at its head and the text that follows it. A
/// description written by any other client, or a head that cannot be read,
/// is all text.
fn split(description: &str) -> (Option<Raw>, &str) {
    let Some(rest) = description.strip_prefix(PREFIX) else {
        return (None, description);
    };
    let Some(end) = rest.find(SUFFIX) else {
        return (None, description);
    };
    match serde_json::from_str::<Raw>(&rest[..end]) {
        Ok(raw) => {
            let body = &rest[end + SUFFIX.len()..];
            (Some(raw.carried()), body.strip_prefix('\n').unwrap_or(body))
        }
        Err(_) => (None, description),
    }
}

/// `raw` and `body` put back together into a description. A look that
/// sets nothing writes no head at all.
fn compose(raw: &Raw, body: &str) -> String {
    if !raw.is_set() {
        return body.to_owned();
    }
    let head = serde_json::to_string(&Written { v: 1, raw }).unwrap_or_default();
    if body.is_empty() {
        format!("{PREFIX}{head}{SUFFIX}")
    } else {
        format!("{PREFIX}{head}{SUFFIX}\n{body}")
    }
}

impl Look {
    /// The look at the head of `description`.
    #[cfg(test)]
    pub(super) fn of(description: &str) -> Self {
        split(description)
            .0
            .as_ref()
            .map_or_else(Self::default, Self::drawn)
    }

    /// `raw`, read for drawing.
    fn drawn(raw: &Raw) -> Self {
        let picture = |source: Option<&str>| {
            source
                .and_then(crate::rich::embedded_picture)
                .and_then(crate::picture::picture)
                .map(Arc::new)
        };
        let banner = raw.banner.as_ref();
        Self {
            icon: picture(raw.icon.as_deref()),
            banner: picture(banner.and_then(|banner| banner.image.as_deref())),
            banner_color: banner
                .and_then(|banner| banner.color.as_deref())
                .and_then(crate::theme::parse_color)
                .map(Hsla::from),
        }
    }
}

/// What a channel's sheet keeps while it is open.
#[derive(Default)]
pub(super) struct State {
    /// The look its description carries, as drawn.
    pub look: Look,
    /// The look as written.
    raw: Raw,
    /// The description, whole, and the text after its look.
    description: String,
    body: String,
    /// The sheet turned to changing the channel, while it is.
    editing: Option<Editing>,
    /// The key takeover being asked for: with a full wipe, or keeping what
    /// was said. `None` until the button is pressed.
    takeover: Option<bool>,
}

impl State {
    /// Take in `description`, as it has arrived.
    pub(super) fn read(&mut self, description: &str) {
        let (raw, body) = split(description);
        let raw = raw.unwrap_or_default();
        self.look = Look::drawn(&raw);
        self.raw = raw;
        self.body = body.to_owned();
        self.description = description.to_owned();
    }
}

/// The open sheet's state, if a channel's sheet is open.
fn state(shell: &mut Shell) -> Option<&mut State> {
    shell
        .info
        .as_mut()
        .filter(|info| matches!(info.subject, Subject::Channel(_)))
        .map(|info| &mut info.channel)
}

/// Who the sheet counts as the channel's: who is standing in it, and who
/// holds its key while elsewhere.
pub(super) struct Who {
    pub here: Vec<User>,
    pub holders: Vec<KeyHolder>,
    /// The holders not standing in it.
    pub absent: Vec<KeyHolder>,
}

impl Who {
    fn of(shell: &Shell, channel: &Channel) -> Self {
        let here: Vec<User> = shell.occupants(channel.id).cloned().collect();
        let holders = if channel.history {
            shell.engine.key_holders(channel.id)
        } else {
            Vec::new()
        };
        // Absent is who is not standing here, whatever the server says of
        // their being connected: somebody in another room still belongs.
        let absent = holders
            .iter()
            .filter(|holder| {
                !here
                    .iter()
                    .any(|user| user.hash.as_ref() == Some(&holder.hash))
            })
            .cloned()
            .collect();
        Self {
            here,
            holders,
            absent,
        }
    }

    fn members(&self) -> usize {
        self.here.len() + self.absent.len()
    }
}

/// The sheet for `channel`, with what `info` has read of its description,
/// and the cropper over it while a picture is being cut.
pub(super) fn render(
    shell: &Shell,
    info: &Info,
    channel: &Channel,
    theme: &Theme,
    window: &Window,
    cx: &mut Context<Shell>,
) -> AnyElement {
    let who = Who::of(shell, channel);
    let viewport = window.viewport_size();
    let wide = f32::from(viewport.width) >= WIDE_FROM;
    let width = if wide { 900.0_f32 } else { 560.0 };
    let width = width.min(f32::from(viewport.width) - 32.0).max(320.0);
    let high = (f32::from(viewport.height) * 0.92).min(860.0);
    let cards = cards(shell, info, channel, &who, theme, cx);
    let body = if wide {
        let (first, second) = balanced(cards);
        div()
            .flex()
            .gap(px(12.0))
            .items_start()
            .child(column(first).flex_1().min_w_0())
            .child(column(second).flex_1().min_w_0())
    } else {
        column(cards.into_iter().map(|(card, _)| card).collect())
    };
    let sheet = Dialog::new("info")
        .w(px(width))
        .max_h(px(high))
        .on_dismiss(cx.listener(|shell, _, _, cx| {
            shell.info = None;
            cx.notify();
        }))
        .child(head(channel, info, &who, theme, cx))
        .child(super::kit::ScrollArea::div(
            "info-body",
            div()
                .id("info-body")
                .flex_1()
                .min_h_0()
                .overflow_y_scroll()
                .px(px(22.0))
                .pb(px(22.0))
                .child(body),
        ));
    let cropping = info
        .channel
        .editing
        .as_ref()
        .and_then(|editing| editing.cropping.clone());
    div()
        .absolute()
        .top_0()
        .left_0()
        .size_full()
        .child(sheet)
        .children(cropping)
        .into_any_element()
}

/// A column of cards.
fn column(cards: Vec<AnyElement>) -> Div {
    div().flex().flex_col().gap(px(12.0)).children(cards)
}

/// The cards, in two columns about as tall as each other, in order: what
/// the web UI's two balanced columns of cards do.
fn balanced(cards: Vec<(AnyElement, usize)>) -> (Vec<AnyElement>, Vec<AnyElement>) {
    let total: usize = cards.iter().map(|(_, rows)| rows).sum();
    // Where the first column comes closest to half of it all.
    let mut split = 1;
    let mut best = usize::MAX;
    let mut before = 0;
    for (at, (_, rows)) in cards.iter().enumerate() {
        before += rows;
        let off = (before * 2).abs_diff(total);
        if at + 1 < cards.len() && off < best {
            best = off;
            split = at + 1;
        }
    }
    let mut first = Vec::new();
    let mut second = Vec::new();
    for (at, (card, _)) in cards.into_iter().enumerate() {
        if at < split {
            first.push(card);
        } else {
            second.push(card);
        }
    }
    (first, second)
}

/// The cards, in the web UI's order, each with about how many rows tall
/// it is.
fn cards(
    shell: &Shell,
    info: &Info,
    channel: &Channel,
    who: &Who,
    theme: &Theme,
    cx: &mut Context<Shell>,
) -> Vec<(AnyElement, usize)> {
    let mut cards = Vec::new();
    match &info.channel.editing {
        Some(editing) => cards.push((edit::card(editing, theme, cx), 14)),
        None => cards.push((description(info, theme, cx), 4)),
    }
    let (about, activity) = facts(shell, channel, who, theme, cx);
    cards.push((about, 6));
    cards.push((activity, 6));
    cards.push((
        members::card(info, channel, who, theme, cx),
        3 + who.members() * 2,
    ));
    if shell.panels.settings.user_mode.developer() {
        cards.push((dev::permissions(channel, theme, cx), 9));
        cards.push((dev::offload(shell, channel, theme), 10));
    }
    cards
}

/// What the channel says about itself.
fn description(info: &Info, theme: &Theme, cx: &mut Context<Shell>) -> AnyElement {
    let text = match &info.page {
        Some(page) if page.is_empty() => div()
            .text_size(px(12.0))
            .italic()
            .text_color(theme.c.dim)
            .child(t!("No description"))
            .into_any_element(),
        Some(page) => super::pages::about(info.subject, page, theme, cx),
        // Still being read: the card keeps its place.
        None => div().h(px(18.0)).into_any_element(),
    };
    card(&t!("Description"), None, theme)
        .child(text)
        .into_any_element()
}

/// The channel's own facts, and what goes on in it.
fn facts(
    shell: &Shell,
    channel: &Channel,
    who: &Who,
    theme: &Theme,
    cx: &mut Context<Shell>,
) -> (AnyElement, AnyElement) {
    let parent = channel
        .parent
        .and_then(|id| shell.snapshot.channels.iter().find(|known| known.id == id))
        .map_or_else(|| t!("Root"), |parent| parent.name.clone());
    let max_users = match channel.max_users {
        0 => t!("Unlimited"),
        limit => limit.to_string().into(),
    };
    let about = card(&t!("Channel"), None, theme)
        .child(fact(t!("Channel ID"), channel.id.to_string(), false, theme))
        .child(fact(t!("Parent"), parent, false, theme))
        .child(fact(t!("Max users"), max_users, false, theme))
        .child(fact(
            t!("Position"),
            channel.position.to_string(),
            false,
            theme,
        ))
        .when(channel.history, |card| {
            card.child(fact(
                t!("Keys held by"),
                who.holders.len().to_string(),
                false,
                theme,
            ))
        });
    let activity = card(&t!("Activity"), None, theme)
        .child(fact(t!("Members"), who.members().to_string(), false, theme))
        .child(fact(
            t!("In voice"),
            who.here.len().to_string(),
            false,
            theme,
        ))
        .children(conversation_facts(shell, channel, theme, cx));
    (about.into_any_element(), activity.into_any_element())
}

/// What the conversation says about the room - only where it is the one
/// held open: a room nobody has opened has not had no messages today.
fn conversation_facts(
    shell: &Shell,
    channel: &Channel,
    theme: &Theme,
    cx: &mut Context<Shell>,
) -> Vec<Div> {
    if shell.shown != Some(Conversation::Channel(channel.id)) {
        return Vec::new();
    }
    let viewer = cx.weak_entity();
    let clock = shell.setting_of(0, &viewer).1;
    let now_ms = u64::try_from(chrono::Utc::now().timestamp_millis()).unwrap_or(0);
    // Since midnight on the clock the reader reads times on.
    let day = clock.zone.wall_seconds(now_ms).div_euclid(86_400);
    let today = shell
        .messages
        .iter()
        .filter_map(|message| message.sent_at_ms)
        .filter(|&at| clock.zone.wall_seconds(at).div_euclid(86_400) == day)
        .count();
    let pinned = shell
        .messages
        .iter()
        .filter(|message| message.pinned)
        .count();
    let last = shell
        .messages
        .iter()
        .filter_map(|message| message.sent_at_ms)
        .max();
    let mut facts = vec![fact(t!("Messages today"), today.to_string(), false, theme)];
    if let Some(last) = last.filter(|&last| last > 0) {
        facts.push(fact(
            t!("Last message"),
            clock.read(Some(last)),
            false,
            theme,
        ));
    }
    facts.push(fact(t!("Pinned"), pinned.to_string(), false, theme));
    facts
}

/// The banner with its buttons, and the room's icon, name, kind and count
/// across its lower edge. While the room is being changed, the look it is
/// being changed to.
fn head(
    channel: &Channel,
    info: &Info,
    who: &Who,
    theme: &Theme,
    cx: &mut Context<Shell>,
) -> AnyElement {
    let look = info
        .channel
        .editing
        .as_ref()
        .map_or(&info.channel.look, |editing| &editing.look);
    // Dark enough for white to read on: more so over a photograph.
    let chrome = gpui::hsla(
        0.0,
        0.0,
        0.0,
        if look.banner.is_some() { 0.45 } else { 0.32 },
    );
    let editing = info.channel.editing.is_some();
    div()
        .debug_selector(|| "channel-sheet".to_owned())
        .flex_none()
        .relative()
        .child(banner(channel, look, theme))
        .child(buttons(channel, editing, chrome, theme, cx))
        .child(
            div()
                .relative()
                .flex()
                .items_end()
                .gap(px(12.0))
                .px(px(22.0))
                .mt(px(-26.0))
                .pb(px(14.0))
                .child(tile(look, theme))
                .child(identity(channel, who, theme)),
        )
        .into_any_element()
}

/// The banner across the top: the room's picture or colour.
fn banner(channel: &Channel, look: &Look, theme: &Theme) -> Div {
    // A room that set no banner keeps a rake hashed from its name, as a
    // person without one does, the same on every screen that draws it.
    let [from, _, to] = user_tint(&format!("#{}", channel.name));
    div()
        .h(px(BANNER))
        .rounded_t(theme.skin.radius_xl)
        .overflow_hidden()
        .map(|banner| match look.banner_color {
            Some(color) => banner.bg(color),
            None => banner.bg(linear_gradient(
                150.0,
                linear_color_stop(from, 0.0),
                linear_color_stop(to, 1.0),
            )),
        })
        .when_some(look.banner.clone(), |banner, picture| {
            banner.child(
                gpui::img(crate::pictures::shown(
                    &picture,
                    crate::pictures::Fit::Sheet,
                ))
                .size_full()
                .object_fit(gpui::ObjectFit::Cover),
            )
        })
}

/// What can be done from the banner: edit the room, if allowed and not
/// already doing so, and close.
fn buttons(
    channel: &Channel,
    editing: bool,
    chrome: Hsla,
    theme: &Theme,
    cx: &mut Context<Shell>,
) -> Div {
    let id = channel.id;
    let edit = (channel.rights.has(Right::WRITE) && !editing).then(|| {
        div()
            .id("channel-sheet-edit")
            .debug_selector(|| "channel-sheet-edit".to_owned())
            .flex()
            .items_center()
            .gap(px(6.0))
            .h(px(26.0))
            .px(px(10.0))
            .rounded(theme.skin.radius_md)
            .bg(chrome)
            .cursor_pointer()
            .text_size(px(11.0))
            .font_weight(EMPHASIS)
            .text_color(gpui::white())
            .child(icon("pencil", 11.0, gpui::white()))
            .child(t!("Edit channel"))
            .on_click(cx.listener(move |shell, _, window, cx| {
                edit::start(shell, id, window, cx);
            }))
    });
    div()
        .absolute()
        .top(px(12.0))
        .right(px(12.0))
        .flex()
        .items_center()
        .gap(px(8.0))
        .children(edit)
        .child(
            IconButton::new("info-close", "x")
                .size(26.0)
                .glyph_size(12.0)
                .variant(Variant::Filled)
                .corner(Corner::Pill)
                .tip(t!("Close channel info"))
                .on_click(cx.listener(|shell, _, _, cx| {
                    shell.info = None;
                    cx.notify();
                })),
        )
}

/// The room's icon, framed in the window's colour, or its mark.
fn tile(look: &Look, theme: &Theme) -> Div {
    div()
        .flex_none()
        .size(px(TILE + 2.0 * RING))
        .p(px(RING))
        .rounded(theme.skin.radius_lg)
        .bg(theme.c.bg0)
        .child(
            div()
                .size_full()
                .rounded(theme.skin.radius_lg)
                .overflow_hidden()
                .bg(theme.c.accent_soft)
                .flex()
                .items_center()
                .justify_center()
                .map(|tile| match look.icon.clone() {
                    Some(picture) => tile.child(
                        gpui::img(crate::pictures::shown(&picture, crate::pictures::Fit::Face))
                            .size_full()
                            .object_fit(gpui::ObjectFit::Cover),
                    ),
                    None => tile.child(icon("hash", 26.0, theme.c.accent)),
                }),
        )
}

/// The room's name and kind, and how many are in it.
fn identity(channel: &Channel, who: &Who, theme: &Theme) -> Div {
    let here = who.here.len();
    let members = t!(
        "{{count}} member",
        "{{count}} members",
        count = who.members()
    );
    let line = div()
        .mt(px(4.0))
        .flex()
        .items_center()
        .gap(px(6.0))
        .text_size(px(12.0))
        .child(div().size(px(8.0)).rounded_full().bg(if here > 0 {
            theme.c.ok
        } else {
            theme.c.dim
        }))
        .child(div().text_color(theme.c.muted).child(t!(
            "{{count}} in voice",
            "{{count}} in voice",
            count = here
        )))
        .child(div().text_color(theme.c.dim).child(members));
    div()
        .min_w_0()
        .pb(px(2.0))
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(8.0))
                .child(
                    div()
                        .min_w_0()
                        .truncate()
                        .text_size(px(18.0))
                        .font_weight(gpui::FontWeight::BOLD)
                        .text_color(theme.c.text)
                        .child(channel.name.clone()),
                )
                .child(
                    div()
                        .debug_selector(|| "channel-kind".to_owned())
                        .flex_none()
                        .px(px(8.0))
                        .py(px(2.0))
                        .rounded(theme.skin.radius_lg)
                        .bg(theme.c.card2)
                        .text_size(px(10.0))
                        .font_weight(gpui::FontWeight::MEDIUM)
                        .text_color(theme.c.muted)
                        .child(super::about::kind(channel)),
                ),
        )
        .child(line)
}

/// One of the sheet's blocks: a raised card under a small capital title,
/// with what is beside the title, if anything.
fn card(title: &str, chip: Option<AnyElement>, theme: &Theme) -> Div {
    div()
        .flex()
        .flex_col()
        .px(px(16.0))
        .py(px(14.0))
        .rounded(theme.skin.radius_lg)
        .bg(theme.c.card)
        .border_1()
        .border_color(theme.c.line)
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(10.0))
                .mb(px(10.0))
                .child(caps(title, 10.5, theme))
                .children(chip),
        )
}

/// The tracked-out capitals a card and its groups are headed with.
fn caps(text: &str, size: f32, theme: &Theme) -> AnyElement {
    div()
        .text_size(px(size))
        .font_weight(EMPHASIS)
        .text_color(theme.c.dim)
        .child(text.to_uppercase())
        .into_any_element()
}

/// A label on the left and its value on the right, as every row of a
/// card; `mono`, in the face code is set in.
fn fact(label: SharedString, value: impl Into<SharedString>, mono: bool, theme: &Theme) -> Div {
    div()
        .flex()
        .items_center()
        .gap(px(16.0))
        .py(px(3.0))
        .text_size(px(12.0))
        .child(div().flex_none().text_color(theme.c.muted).child(label))
        .child(
            div()
                .ml_auto()
                .min_w_0()
                .truncate()
                .font_weight(gpui::FontWeight::MEDIUM)
                .text_color(theme.c.text)
                .when(mono, |value| {
                    value
                        .text_size(px(11.5))
                        .font_family(theme.skin.mono.clone())
                })
                .child(value.into()),
        )
}

#[cfg(test)]
mod tests {
    use super::{Raw, RawBanner, compose, split};

    #[test]
    fn a_look_is_written_back_as_it_was_read() {
        let raw = Raw {
            icon: Some("data:image/jpeg;base64,AAAA".to_owned()),
            banner: Some(RawBanner {
                color: Some("#ff0000".to_owned()),
                image: None,
            }),
        };
        let written = compose(&raw, "<p>hi</p>");
        assert!(
            written.starts_with("<!--FANCYCHAN:{\"v\":1,\"icon\":"),
            "{written}"
        );
        assert!(written.ends_with("-->\n<p>hi</p>"), "{written}");
        let (read, body) = split(&written);
        assert_eq!(read, Some(raw));
        assert_eq!(body, "<p>hi</p>");
    }

    #[test]
    fn a_look_that_sets_nothing_writes_no_head_and_pictures_from_elsewhere_are_dropped() {
        assert_eq!(compose(&Raw::default(), "<p>x</p>"), "<p>x</p>");
        let (read, _) = split("<!--FANCYCHAN:{\"v\":1,\"icon\":\"https://a/b.png\"}-->");
        assert_eq!(read, Some(Raw::default()));
        let (read, body) = split("<!--FANCYCHAN:not json-->text");
        assert_eq!((read, body), (None, "<!--FANCYCHAN:not json-->text"));
    }
}
