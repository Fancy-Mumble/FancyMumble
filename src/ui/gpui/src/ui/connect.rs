//! What the window shows while it is not on a server: the saved servers down
//! the column, and the selected one's landing page - whether it is up, and
//! who to arrive as.

use gpui::{
    AnyElement, Context, Entity, IntoElement, ParentElement, SharedString, Styled, div,
    linear_color_stop, linear_gradient, prelude::*, px,
};

use super::Shell;
use super::kit::{Avatar, Button, Chip, ChipTone, Emphasis, IconButton, Radio, Size, Switch, tint};
use super::livery::{BANNER, BANNER_PICTURE};
use super::text_input::{InputEvent, TextInput};
use super::widgets::{EMPHASIS, display_font, icon, label};
use crate::engine::{Connection, SavedServer, ServerPing, Wanted};
use crate::livery::{Livery, Status};
use crate::theme::Theme;

/// Every identity saved for one address.
#[derive(Debug)]
pub(super) struct ServerGroup<'a> {
    /// `host:port`, which is what makes two records the same server.
    pub key: String,
    pub label: &'a SharedString,
    pub host: &'a SharedString,
    pub port: u16,
    pub favorite: bool,
    pub identities: Vec<&'a SavedServer>,
}

/// `servers` grouped by address, in the order each address first appears.
pub(super) fn group(servers: &[SavedServer]) -> Vec<ServerGroup<'_>> {
    let mut groups: Vec<ServerGroup<'_>> = Vec::new();
    for server in servers {
        let key = format!("{}:{}", server.host, server.port);
        if let Some(existing) = groups.iter_mut().find(|group| group.key == key) {
            existing.favorite |= server.favorite;
            existing.identities.push(server);
            continue;
        }
        groups.push(ServerGroup {
            key,
            label: &server.label,
            host: &server.host,
            port: server.port,
            favorite: server.favorite,
            identities: vec![server],
        });
    }
    groups
}

impl Shell {
    /// The saved servers the column lists, narrowed by its search field.
    pub(super) fn listed_servers(&self, cx: &gpui::App) -> Vec<ServerGroup<'_>> {
        let wanted = self.server_search.read(cx).text().trim().to_lowercase();
        group(&self.servers)
            .into_iter()
            .filter(|group| {
                wanted.is_empty()
                    || group.label.to_lowercase().contains(&wanted)
                    || group.key.to_lowercase().contains(&wanted)
            })
            .collect()
    }

    /// The server whose landing page is showing: the one picked, or the first.
    pub(super) fn selected_server(&self) -> Option<ServerGroup<'_>> {
        let mut groups = group(&self.servers);
        let picked = self
            .selected_server
            .as_ref()
            .and_then(|key| groups.iter().position(|group| group.key == *key))
            .unwrap_or(0);
        (picked < groups.len()).then(|| groups.swap_remove(picked))
    }

    /// The identity that would connect: the one picked if it belongs to the
    /// selected server, or that server's first.
    pub(super) fn selected_identity(&self) -> Option<&SavedServer> {
        let server = self.selected_server()?;
        let picked = self.selected_identity.as_ref().and_then(|id| {
            server
                .identities
                .iter()
                .copied()
                .find(|identity| identity.id == *id)
        });
        picked.or_else(|| server.identities.first().copied())
    }

    /// Mark every identity saved for the address `key` a favourite, or
    /// none of them: a server is one when any of its identities is.
    pub(super) fn set_favourite(&mut self, key: &str, favorite: bool, cx: &mut Context<Self>) {
        let changed: Vec<SavedServer> = self
            .servers
            .iter()
            .filter(|saved| format!("{}:{}", saved.host, saved.port) == key)
            .filter(|saved| saved.favorite != favorite)
            .cloned()
            .collect();
        for mut saved in changed {
            saved.favorite = favorite;
            self.engine.save_server(saved);
        }
        self.servers = self.engine.saved_servers();
        cx.notify();
    }

    /// Connect as the chosen identity, with whatever password was typed.
    pub(super) fn connect_selected(&mut self, cx: &mut Context<Self>) {
        let Some(id) = self.selected_identity().map(|identity| identity.id.clone()) else {
            return;
        };
        let password = self.secrets.password.read(cx).text().to_owned();
        let code = self.secrets.code.read(cx).text().trim().to_owned();
        // Kept before it is tried, as the web UI keeps it: a wrong one is
        // asked for again, and the one typed then replaces it.
        if self.secrets.remember && !password.is_empty() {
            self.engine.remember_password(&id, Some(password.clone()));
        }
        self.engine
            .connect_with_code(&id, Some(password), Some(code));
        // A code is good for one try. The password stays until the server
        // has said what it thinks of it: one that was right is needed again
        // beside the code of a second factor.
        self.secrets.code.update(cx, |field, _| field.clear());
        cx.notify();
    }
}

/// One line of a card's title: 12.5px at the web UI's leading.
const LINE: f32 = 19.375;

/// The column of saved servers.
pub(super) fn server_column(
    shell: &Shell,
    theme: &Theme,
    cx: &mut Context<Shell>,
) -> impl IntoElement + use<> {
    let selected = shell.selected_server().map(|server| server.key);
    let rows: Vec<AnyElement> = shell
        .listed_servers(cx)
        .iter()
        .map(|server| {
            let current = selected.as_deref() == Some(server.key.as_str());
            server_card(shell, server, current, theme, cx)
        })
        .collect();
    div()
        .flex_none()
        .w(theme.skin.column_width)
        .h_full()
        .flex()
        .flex_col()
        .px(px(9.0))
        .py(px(10.0))
        .bg(theme.c.panel)
        .border_r_1()
        .border_color(theme.c.line)
        .children(column_head(theme, cx))
        .child(
            div()
                .flex_none()
                .mt(px(5.0))
                .h(px(47.0))
                .flex()
                .items_center()
                .gap(px(8.0))
                .px(px(14.0))
                .rounded(theme.skin.radius_lg)
                .bg(theme.c.input)
                .border_1()
                .border_color(theme.c.line2)
                .text_size(px(12.5))
                .child(icon("search", 12.0, theme.c.dim))
                .child(shell.server_search.clone()),
        )
        .children(shell.chrome.carry.map(|carry| carry_card(carry, theme, cx)))
        .child(crate::ui::kit::ScrollArea::div(
            "servers",
            div()
                .id("servers")
                .mt(px(8.0))
                .flex_1()
                .min_h_0()
                .overflow_y_scroll()
                .flex()
                .flex_col()
                .gap(px(3.9))
                .children(rows)
                .child(
                    div()
                        .id("add-server-row")
                        .debug_selector(|| "add-server-row".to_owned())
                        .flex_none()
                        .h(px(38.0))
                        .flex()
                        .items_center()
                        .gap(px(9.0))
                        .px(px(10.0))
                        .rounded(theme.skin.radius_lg)
                        .border_1()
                        .border_dashed()
                        .border_color(theme.c.line2)
                        .cursor_pointer()
                        .text_size(px(11.5))
                        .text_color(theme.c.dim)
                        .on_click(cx.listener(|shell, _, window, cx| {
                            shell.open_editor(None, None, window, cx);
                        }))
                        .child(icon("plus", 14.0, theme.c.dim))
                        .child("Add a server"),
                ),
        ))
        .child(
            div()
                .flex_none()
                .flex()
                .flex_col()
                .child(
                    Button::new("open-certificates", "Certificates")
                        .start_icon("key-round")
                        .size(Size::Small)
                        .wide()
                        .on_click(cx.listener(|shell, _, _, cx| shell.toggle_certificates(cx))),
                )
                .child(
                    Button::new("themes", "Themes")
                        .start_icon("palette")
                        .size(Size::Small)
                        .wide()
                        .on_click(cx.listener(|shell, _, _, cx| shell.toggle_picker(cx))),
                ),
        )
}

/// The head of the column: the way to friends, a rule, and the heading
/// over the servers with the way to add one.
fn column_head(theme: &Theme, cx: &mut Context<Shell>) -> [AnyElement; 3] {
    [
        div()
            .id("friends-row")
            .debug_selector(|| "friends-row".to_owned())
            .flex_none()
            .h(px(38.0))
            .flex()
            .items_center()
            .gap(px(9.0))
            .px(px(10.0))
            .rounded(theme.skin.radius_lg)
            .cursor_pointer()
            .hover({
                let hover = theme.c.hover;
                move |style| style.bg(hover)
            })
            .text_size(px(13.0))
            .font_weight(EMPHASIS)
            .text_color(theme.c.muted)
            .on_click(cx.listener(|shell, _, _, cx| shell.show_friends(cx)))
            .child(icon("users", 16.0, theme.c.muted))
            .child(div().mt(px(2.0)).child(label("Friends", theme)))
            .into_any_element(),
        div()
            .flex_none()
            .h(px(1.0))
            .mt(px(9.0))
            .mx(px(6.0))
            .bg(theme.c.line2)
            .into_any_element(),
        div()
            .flex_none()
            .mt(px(8.0))
            .h(px(36.0))
            .px(px(6.0))
            .flex()
            .items_center()
            .justify_between()
            .child(
                div()
                    .text_size(px(15.0))
                    .font_weight(EMPHASIS)
                    .child(label("Servers", theme)),
            )
            .child(
                link("add-server", "+ Add", theme)
                    .text_size(px(11.0))
                    .on_click(cx.listener(|shell, _, window, cx| {
                        shell.open_editor(None, None, window, cx);
                    })),
            )
            .into_any_element(),
    ]
}

/// A card that is one of a list of choices: washed in the accent when it is
/// the one chosen, a quiet card when it is not.
fn choice_card(chosen: bool, quiet_edge: gpui::Hsla, theme: &Theme) -> gpui::Div {
    let hover = theme.c.hover;
    div()
        .rounded(theme.skin.radius_lg)
        .border_1()
        .cursor_pointer()
        .text_size(px(12.5))
        .line_height(px(LINE))
        .map(|card| {
            if chosen {
                card.bg(theme.c.accent_soft)
                    .border_color(theme.c.accent_line)
            } else {
                card.bg(theme.c.card)
                    .border_color(quiet_edge)
                    .hover(move |style| style.bg(hover))
            }
        })
}

/// A card's name: heavier on the one chosen.
fn choice_name(name: SharedString, chosen: bool) -> gpui::Div {
    div()
        .truncate()
        .font_weight(if chosen {
            EMPHASIS
        } else {
            gpui::FontWeight::MEDIUM
        })
        .child(name)
}

fn server_card(
    shell: &Shell,
    server: &ServerGroup<'_>,
    current: bool,
    theme: &Theme,
    cx: &mut Context<Shell>,
) -> AnyElement {
    let ping = shell.engine.ping(server.host, server.port);
    let identities = server.identities.len();
    let presence = ping.as_ref().map_or_else(
        || "offline".to_owned(),
        |ping| format!("{}/{} online", ping.users, ping.max_users),
    );
    let plural = if identities == 1 {
        "identity"
    } else {
        "identities"
    };
    let key = server.key.clone();
    let tag = server.key.clone();
    choice_card(current, theme.c.line2, theme)
        .id(SharedString::from(server.key.clone()))
        .debug_selector(move || format!("server-{tag}"))
        .flex_none()
        .flex()
        .items_center()
        .h(px(56.9))
        .gap(px(10.0))
        .px(px(10.0))
        .on_click(cx.listener(move |shell, _, _, cx| {
            shell.selected_server = Some(key.clone());
            shell.selected_identity = None;
            shell.secrets.forget(cx);
            cx.notify();
        }))
        .on_mouse_down(gpui::MouseButton::Right, {
            let (key, host, port, favorite) = (
                server.key.clone(),
                server.host.clone(),
                server.port,
                server.favorite,
            );
            cx.listener(move |shell, event: &gpui::MouseDownEvent, _, cx| {
                let items = super::menu::saved_server_items(&key, &host, port, favorite);
                shell.open_menu(event.position, items, cx);
            })
        })
        .child(Avatar::new(server.label).tile(&server.key).size(34.0))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .gap(px(3.0))
                .child(choice_name(server.label.clone(), current))
                .child(
                    div()
                        .truncate()
                        .text_size(px(10.0))
                        .line_height(px(15.5))
                        .text_color(theme.c.dim)
                        .child(format!("{presence} · {identities} {plural}")),
                ),
        )
        .when(server.favorite, |card| {
            card.child(
                // Hung from the card's corner in the web UI, not set in
                // its row: five pixels into the padding, a little low.
                div()
                    .flex_none()
                    .size(px(23.0))
                    .mr(px(-5.0))
                    .mt(px(7.0))
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(icon("star", 13.0, theme.c.warn)),
            )
        })
        .into_any_element()
}

/// The selected server's landing page.
pub(super) fn landing(
    shell: &Shell,
    theme: &Theme,
    cx: &mut Context<Shell>,
) -> impl IntoElement + use<> {
    let Some(server) = shell.selected_server() else {
        return div()
            .flex_1()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap(px(14.0))
            .text_color(theme.c.muted)
            .child("No saved servers yet")
            .child(link("add-first-server", "+ Add a server", theme).on_click(
                cx.listener(|shell, _, window, cx| shell.open_editor(None, None, window, cx)),
            ))
            .into_any_element();
    };
    let address = (server.host.clone(), server.port);
    let ping = shell.engine.ping(server.host, server.port);
    let (livery, status) = shell.page_livery(&server.key, server.host, server.port);
    let livery = livery.as_deref();
    // The server's own name wins over the one it was saved under: the
    // address, which a livery cannot change, stays on the page.
    let name = livery
        .and_then(|livery| livery.name.clone())
        .unwrap_or_else(|| server.label.clone());
    let chosen = shell
        .selected_identity()
        .map(|identity| identity.id.clone());
    // The page scrolls: a server with many identities, or a low window,
    // puts the way onto it below the window's edge.
    crate::ui::kit::ScrollArea::div(
        "landing",
        div()
            .id("landing")
            .flex_1()
            .min_w_0()
            .h_full()
            .relative()
            .flex()
            .flex_col()
            .items_center()
            .overflow_y_scroll()
            .pb(px(28.0))
            .child(banner(&server, &name, livery, theme))
            .child(presented(&server, &name, livery, ping.as_ref(), theme, cx))
            .child(
                div()
                    .mt(px(20.0))
                    .w(px(556.0))
                    .max_w_full()
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .mt(px(-1.0))
                                    .text_size(px(10.5))
                                    .line_height(px(14.7))
                                    .font_weight(EMPHASIS)
                                    .text_color(theme.c.dim)
                                    .child("JOIN AS"),
                            )
                            .child(link("new-identity", "+ New identity", theme).on_click(
                                cx.listener(move |shell, _, window, cx| {
                                    shell.open_editor(None, Some(&address), window, cx);
                                }),
                            )),
                    )
                    .child(div().mt(px(8.0)).flex().flex_col().gap(px(7.0)).children(
                        server.identities.iter().map(|identity| {
                            let chosen = chosen.as_ref() == Some(&identity.id);
                            identity_row(identity, chosen, theme, cx)
                        }),
                    ))
                    .child(connect_row(shell, theme, cx))
                    // Said under the way in, unless it is said beside the field
                    // it is about.
                    .when_some(
                        shell.notice.clone().filter(|_| !shell.secrets.asks()),
                        |form, notice| {
                            form.child(
                                div()
                                    .mt(px(8.0))
                                    .text_size(px(12.5))
                                    .text_color(theme.c.bad)
                                    .child(notice),
                            )
                        },
                    ),
            )
            .child(address_pill(&server, status)),
    )
    .into_any_element()
}

/// Who the server is, under its banner: its tile across the banner's lower
/// edge, its name, the line its livery puts under it, what is known of it
/// with the chips its livery gives it, and its greeting.
fn presented(
    server: &ServerGroup<'_>,
    name: &SharedString,
    livery: Option<&Livery>,
    ping: Option<&ServerPing>,
    theme: &Theme,
    cx: &mut Context<Shell>,
) -> impl IntoElement + use<> {
    div()
        .w_full()
        .flex()
        .flex_col()
        .items_center()
        .child(
            // In a frame of the window's own colour.
            div()
                .debug_selector(|| "landing-tile".to_owned())
                .mt(px(-48.0))
                .p(px(3.0))
                .rounded(theme.skin.radius_xl)
                .bg(theme.c.bg0)
                .shadow(shadow(10.0, 30.0, gpui::hsla(0.0, 0.0, 0.0, 0.3)))
                .child(
                    Avatar::new(name)
                        .tile(&server.key)
                        .picture(livery.and_then(|livery| livery.icon.as_ref()))
                        .size(72.0),
                ),
        )
        .child(
            div()
                .debug_selector(|| "landing-name".to_owned())
                .mt(px(10.0))
                .font_family(display_font(theme))
                .text_size(px(23.0))
                .line_height(px(27.6))
                .font_weight(gpui::FontWeight::BOLD)
                .child(name.clone()),
        )
        .children(
            livery
                .and_then(|livery| livery.tagline.as_ref())
                .map(|text| super::livery::tagline(text, theme)),
        )
        .child(facts(
            ping,
            livery.map(|livery| super::livery::tags(livery, cx)),
            theme,
        ))
        .children(
            livery
                .and_then(|livery| livery.motd.as_ref())
                .map(|text| super::livery::greeting(text, theme)),
        )
}

/// How many of something, in words.
fn count_of(count: usize, one: &str, many: &str) -> Option<String> {
    match count {
        0 => None,
        1 => Some(format!("1 {one}")),
        more => Some(format!("{more} {many}")),
    }
}

/// The offer to bring over what the web client on this computer holds:
/// made above the saved servers, once.
fn carry_card(
    carry: crate::engine::CarryOver,
    theme: &Theme,
    cx: &mut Context<Shell>,
) -> impl IntoElement + use<> {
    let what: Vec<String> = [
        count_of(carry.servers, "server", "servers"),
        count_of(carry.certificates, "certificate", "certificates"),
    ]
    .into_iter()
    .flatten()
    .collect();
    let says = format!(
        "Fancy Mumble's web client on this computer has {} this one does not.",
        what.join(" and ")
    );
    div()
        .debug_selector(|| "carry".to_owned())
        .flex_none()
        .mt(px(8.0))
        .p(px(12.0))
        .flex()
        .flex_col()
        .gap(px(8.0))
        .rounded(theme.skin.radius_lg)
        .bg(theme.c.accent_soft)
        .border_1()
        .border_color(theme.c.accent_line)
        .child(
            div()
                .text_size(px(12.5))
                .font_weight(EMPHASIS)
                .child("Bring your servers over?"),
        )
        .child(
            div()
                .text_size(px(11.5))
                .text_color(theme.c.muted)
                .child(SharedString::from(says)),
        )
        .child(
            div()
                .flex()
                .gap(px(6.0))
                .child(
                    Button::new("carry-now", "Bring them over")
                        .emphasis(Emphasis::Contained)
                        .size(Size::Small)
                        .on_click(cx.listener(|shell, _, _, cx| shell.carry_now(cx))),
                )
                .child(
                    Button::new("carry-decline", "Not now")
                        .size(Size::Small)
                        .on_click(cx.listener(|shell, _, _, cx| shell.decline_carry(cx))),
                ),
        )
}

/// A shadow straight down, as CSS writes one.
fn shadow(drop: f32, blur: f32, color: gpui::Hsla) -> Vec<gpui::BoxShadow> {
    crate::theme::Shadow { drop, blur, color }.cast()
}

/// The strip across the top of the landing page, in the server's colours,
/// fading into the window: the server's banner picture, taller, where its
/// livery has one, and its name set large and faint where it has none.
fn banner(
    server: &ServerGroup<'_>,
    name: &SharedString,
    livery: Option<&Livery>,
    theme: &Theme,
) -> impl IntoElement + use<> {
    let picture = livery.and_then(super::livery::banner_picture);
    let height = if picture.is_some() {
        BANNER_PICTURE
    } else {
        BANNER
    };
    let (from, to) = tint(&server.key);
    let faint = |color: gpui::Hsla| gpui::Hsla { a: 0.35, ..color };
    let clear = gpui::Hsla {
        a: 0.0,
        ..theme.c.bg0
    };
    div()
        .flex_none()
        .w_full()
        .h(px(height))
        .relative()
        .bg(linear_gradient(
            120.0,
            linear_color_stop(faint(from), 0.0),
            linear_color_stop(faint(to), 1.0),
        ))
        .overflow_hidden()
        .children(picture)
        .when(height == BANNER, |banner| {
            banner.child(faint_name(name, theme))
        })
        // The lower three fifths fade into the window.
        .child(
            div()
                .absolute()
                .top(px(height * 0.4))
                .left_0()
                .w_full()
                .h(px(height * 0.6))
                .bg(linear_gradient(
                    180.0,
                    linear_color_stop(clear, 0.0),
                    linear_color_stop(theme.c.bg0, 1.0),
                )),
        )
}

/// The server's name set large and faint across a banner with no picture.
fn faint_name(name: &SharedString, theme: &Theme) -> impl IntoElement + use<> {
    div()
        .absolute()
        .top(px(40.9))
        .left_0()
        .w_full()
        .flex()
        .justify_center()
        .font_family(super::widgets::display_font_at(theme, 44.0))
        .text_size(px(44.0))
        .line_height(px(68.2))
        // The web UI's `letter-spacing: 2.2px`.
        .letter_spacing(0.05)
        .font_weight(gpui::FontWeight::BOLD)
        .text_color(gpui::hsla(0.0, 0.0, 1.0, 0.25))
        .child(name.clone())
}

/// Whether the server is up, how far away it is, and what it runs; then the
/// chips its livery gives it.
fn facts(
    ping: Option<&ServerPing>,
    tags: Option<Vec<AnyElement>>,
    theme: &Theme,
) -> impl IntoElement + use<> {
    let chip = || Chip::new(ChipTone::Neutral);
    let row = div()
        .debug_selector(|| "landing-facts".to_owned())
        .mt(px(12.0))
        .max_w(px(620.0))
        .flex()
        .flex_wrap()
        .justify_center()
        .items_center()
        .gap(px(8.0));
    let row = match ping {
        None => row.child(Chip::new(ChipTone::Dim).child("offline")),
        Some(ping) => row
            .child(
                Chip::new(ChipTone::Ok)
                    .child(div().size(px(6.0)).rounded_full().bg(theme.c.ok))
                    .child(format!("{}/{} online", ping.users, ping.max_users)),
            )
            .child(chip().child(format!("{} ms", ping.latency_ms)))
            .child(chip().child(format!("Mumble {}", ping.version))),
    };
    row.children(tags.into_iter().flatten())
}

fn identity_row(
    identity: &SavedServer,
    chosen: bool,
    theme: &Theme,
    cx: &mut Context<Shell>,
) -> impl IntoElement + use<> {
    let id = identity.id.clone();
    let tag = identity.id.clone();
    choice_card(chosen, theme.c.line, theme)
        .id(identity.id.clone())
        .debug_selector(move || format!("identity-{tag}"))
        .flex()
        .flex_col()
        // A click chooses the identity; a double click goes onto the server
        // as it.
        .on_click(cx.listener(move |shell, event: &gpui::ClickEvent, _, cx| {
            if shell.selected_identity.as_ref() != Some(&id) {
                shell.secrets.forget(cx);
            }
            shell.selected_identity = Some(id.clone());
            if event.click_count() >= 2 && shell.snapshot.connection != Connection::Connecting {
                shell.connect_selected(cx);
            }
            cx.notify();
        }))
        .child(identity_line(identity, chosen, theme, cx))
}

/// The line of an identity's card: who it is, and the ways to edit and
/// choose it.
fn identity_line(
    identity: &SavedServer,
    chosen: bool,
    theme: &Theme,
    cx: &mut Context<Shell>,
) -> impl IntoElement + use<> {
    let edit_tag = identity.id.clone();
    let edited = identity.clone();
    // The web UI's card is 57.6 tall with its edge: the line is that, less
    // the card's edge above and below it.
    div()
        .h(px(57.6 - 2.0))
        .flex()
        .items_center()
        .gap(px(11.0))
        .pl(px(8.0))
        .pr(px(12.0))
        // The grip the web UI reorders identities by; here it only marks
        // the row.
        .child(
            div()
                .flex_none()
                .w(px(16.0))
                .flex()
                .justify_center()
                .opacity(0.75)
                .child(icon("grip-vertical", 14.0, theme.c.dim)),
        )
        .child(Avatar::new(&identity.username).size(34.0))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .child(choice_name(identity.username.clone(), chosen))
                .child(
                    div()
                        .truncate()
                        .mt(px(1.0))
                        .mb(px(-1.0))
                        .text_size(px(10.5))
                        .line_height(px(16.275))
                        .text_color(theme.c.muted)
                        .child(
                            identity
                                .certificate
                                .clone()
                                .unwrap_or_else(|| "no certificate".into()),
                        ),
                ),
        )
        .child(
            IconButton::new("edit", "pencil")
                .tip("Edit this identity")
                .selector(format!("edit-{edit_tag}"))
                .size(27.0)
                .glyph_size(13.0)
                .on_click(cx.listener(move |shell, _, window, cx| {
                    shell.open_editor(Some(edited.clone()), None, window, cx);
                    // Not also a choice of this identity.
                    cx.stop_propagation();
                })),
        )
        .child(Radio::new(chosen))
}

/// A field for something typed to get onto a server.
fn secret_field(field: Entity<TextInput>, theme: &Theme) -> gpui::Div {
    div()
        .h(px(38.0))
        .flex()
        .items_center()
        .px(px(12.0))
        .rounded(theme.skin.radius_md)
        .bg(theme.c.input)
        .border_1()
        .border_color(theme.c.line)
        .text_size(px(13.0))
        .child(field)
}

/// What is typed to get onto a server and kept nowhere: a password, and
/// the code of a second factor. Neither is asked for until a server has
/// turned the user away for want of it.
pub(super) struct Secrets {
    pub password: Entity<TextInput>,
    pub code: Entity<TextInput>,
    wants_password: bool,
    wants_code: bool,
    /// The dialog has just been raised, or raised again: its field takes
    /// the keyboard when the window is next drawn.
    focus_due: bool,
    /// Keep the password typed for this saved identity, as the web UI's
    /// "Remember for this saved server".
    pub remember: bool,
}

impl Secrets {
    /// With the password's field already made, since Enter in it connects.
    pub(super) fn new(password: Entity<TextInput>, cx: &mut Context<Shell>) -> Self {
        let code = cx.new(|cx| TextInput::new("6-digit code from your authenticator app", cx));
        cx.subscribe(&code, |shell, _, event, cx| {
            if matches!(event, InputEvent::Submitted(_)) {
                shell.connect_selected(cx);
            }
        })
        .detach();
        Self {
            password,
            code,
            wants_password: false,
            wants_code: false,
            focus_due: false,
            remember: false,
        }
    }

    /// Whether anything is asked for.
    pub(super) const fn asks(&self) -> bool {
        self.wants_password || self.wants_code
    }

    /// A server turned the user away for want of this.
    pub(super) fn asked(&mut self, wanted: Wanted, cx: &mut Context<Shell>) {
        match wanted {
            // The one typed was wrong, or there was none.
            Wanted::Password => {
                self.wants_password = true;
                self.password.update(cx, |field, _| field.clear());
            }
            // The password got this far: it is kept for the next try.
            Wanted::Code => self.wants_code = true,
        }
        self.focus_due = true;
        cx.notify();
    }

    /// Give the keyboard to the field the dialog asks for, once after it
    /// is raised: the code when one is wanted, the password otherwise.
    pub(super) fn take_focus(&mut self, window: &mut gpui::Window, cx: &mut Context<Shell>) {
        if !std::mem::take(&mut self.focus_due) || !self.asks() {
            return;
        }
        let field = if self.wants_code {
            self.code.clone()
        } else {
            self.password.clone()
        };
        field.update(cx, |field, cx| field.focus(window, cx));
    }

    /// Let go of what was typed and stop asking: the user is on the server,
    /// or looking at another identity.
    pub(super) fn forget(&mut self, cx: &mut Context<Shell>) {
        self.wants_password = false;
        self.wants_code = false;
        self.focus_due = false;
        self.remember = false;
        self.password.update(cx, |field, _| field.clear());
        self.code.update(cx, |field, _| field.clear());
    }
}

/// The web UI's connection challenge: what the server turned the user away
/// for want of - a password, the code of a second factor - asked for in a
/// dialog over the page, with what the server said and the ways out. `None`
/// while nothing is asked for.
pub(super) fn challenge(
    shell: &Shell,
    theme: &Theme,
    cx: &mut Context<Shell>,
) -> Option<AnyElement> {
    let secrets = &shell.secrets;
    if !secrets.asks() {
        return None;
    }
    let identity = shell.selected_identity()?;
    let target = format!("{}:{}", identity.host, identity.port);
    let title = if secrets.wants_code {
        "Two-factor authentication"
    } else {
        "Server password required"
    };
    let typed = if secrets.wants_code {
        secrets.code.read(cx).text().trim().len() == 6
    } else {
        !secrets.password.read(cx).text().is_empty()
    };
    Some(
        super::kit::Dialog::new("challenge")
            .w(px(400.0))
            .max_w_full()
            .gap(px(14.0))
            .p(px(22.0))
            .on_dismiss(cx.listener(|shell, _, _, cx| {
                shell.secrets.forget(cx);
                cx.notify();
            }))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(2.0))
                    .child(
                        div()
                            .text_size(px(10.5))
                            .font_weight(EMPHASIS)
                            .text_color(theme.c.dim)
                            .child("SECURE CONNECTION"),
                    )
                    .child(div().text_size(px(15.0)).font_weight(EMPHASIS).child(title)),
            )
            .child(
                div()
                    .text_size(px(12.0))
                    .text_color(theme.c.muted)
                    .child(format!("Connect as {} to {target}.", identity.username)),
            )
            .when_some(shell.notice.clone(), |dialog, said| {
                dialog.child(
                    div()
                        .debug_selector(|| "refusal".to_owned())
                        .px(px(12.0))
                        .py(px(8.0))
                        .rounded(theme.skin.radius_md)
                        .bg(theme.c.bad.opacity(0.12))
                        .border_1()
                        .border_color(theme.c.bad.opacity(0.35))
                        .text_size(px(12.5))
                        .text_color(theme.c.bad)
                        .child(said),
                )
            })
            .when(secrets.wants_password, |dialog| {
                dialog.child(secret_field(secrets.password.clone(), theme))
            })
            .when(secrets.wants_code, |dialog| {
                dialog.child(secret_field(secrets.code.clone(), theme))
            })
            // Offered on the password prompt only, as the web UI offers it.
            .when(secrets.wants_password && !secrets.wants_code, |dialog| {
                dialog.child(remember_row(secrets.remember, cx))
            })
            .child(challenge_buttons(typed, cx))
            .into_any_element(),
    )
}

/// Whether the password typed is kept for the saved server.
fn remember_row(remember: bool, cx: &mut Context<Shell>) -> impl IntoElement + use<> {
    div()
        .id("challenge-remember")
        .debug_selector(|| "challenge-remember".to_owned())
        .flex()
        .items_center()
        .gap(px(8.0))
        .cursor_pointer()
        .text_size(px(12.0))
        .on_click(cx.listener(|shell, _, _, cx| {
            shell.secrets.remember = !shell.secrets.remember;
            cx.notify();
        }))
        .child(super::kit::TickBox::new(remember))
        .child("Remember for this saved server")
}

/// The challenge's ways out: give up, or connect once something is typed.
fn challenge_buttons(typed: bool, cx: &mut Context<Shell>) -> impl IntoElement + use<> {
    div()
        .mt(px(4.0))
        .flex()
        .items_center()
        .justify_end()
        .gap(px(8.0))
        .child(
            Button::new("challenge-cancel", "Cancel")
                .selector("challenge-cancel")
                .on_click(cx.listener(|shell, _, _, cx| {
                    shell.secrets.forget(cx);
                    cx.notify();
                })),
        )
        .child(
            Button::new("challenge-submit", "Connect securely")
                .selector("challenge-submit")
                .emphasis(Emphasis::Contained)
                .disabled(!typed)
                .on_click(cx.listener(|shell, _, _, cx| shell.connect_selected(cx))),
        )
}

/// A text link: "+ Add", "+ New identity".
fn link(id: &'static str, text: &'static str, theme: &Theme) -> gpui::Stateful<gpui::Div> {
    div()
        .id(id)
        .debug_selector(move || id.to_owned())
        .cursor_pointer()
        .text_size(px(11.5))
        .line_height(px(17.825))
        .font_weight(gpui::FontWeight::MEDIUM)
        .text_color(theme.c.accent_text)
        .hover(|style| style.opacity(0.8))
        .child(text)
}

/// The way onto the server, and whether to take it at every launch.
fn connect_row(shell: &Shell, theme: &Theme, cx: &mut Context<Shell>) -> impl IntoElement + use<> {
    let connecting = shell.snapshot.connection == Connection::Connecting;
    let picked = shell
        .selected_identity()
        .map(|identity| identity.id.clone());
    let text = if connecting {
        "Connecting…".to_owned()
    } else {
        let name = shell
            .selected_identity()
            .map_or_else(SharedString::default, |identity| identity.username.clone());
        format!("Connect as {name}")
    };
    let automatic = picked.is_some() && shell.chrome.auto_connect == picked;
    div()
        .mt(px(18.0))
        .flex()
        .items_center()
        .gap(px(12.0))
        .child(
            div()
                .id("connect")
                .debug_selector(|| "connect".to_owned())
                .flex_1()
                .h(px(42.0))
                .flex()
                .items_center()
                .justify_center()
                .rounded(theme.skin.radius_lg)
                .bg(theme.c.accent)
                .shadow(shadow(
                    4.0,
                    14.0,
                    gpui::Hsla {
                        a: 0.4,
                        ..theme.c.accent
                    },
                ))
                .text_size(px(13.0))
                .text_color(theme.c.on_accent)
                .font_weight(EMPHASIS)
                .map(|button| {
                    if connecting {
                        // Under way: a second press would start a second
                        // attempt.
                        button.opacity(0.6)
                    } else {
                        button
                            .cursor_pointer()
                            .hover(|style| style.opacity(0.92))
                            .on_click(cx.listener(|shell, _, _, cx| shell.connect_selected(cx)))
                    }
                })
                .child(label(&text, theme)),
        )
        .child(
            div()
                .id("auto-connect")
                .debug_selector(|| "auto-connect".to_owned())
                .flex_none()
                .flex()
                .items_center()
                .gap(px(8.0))
                .cursor_pointer()
                .text_size(px(11.5))
                .text_color(theme.c.muted)
                .on_click(cx.listener(move |shell, _, _, cx| {
                    shell.chrome.auto_connect = if automatic { None } else { picked.clone() };
                    shell.remember_settings(cx);
                    cx.notify();
                }))
                .child(Switch::new(automatic))
                .child("Auto-connect"),
        )
}

/// The server's address, floating over the banner's trailing corner, with
/// the mark that says where the page's livery came from.
fn address_pill(server: &ServerGroup<'_>, status: Status) -> impl IntoElement + use<> {
    let white = |alpha: f32| gpui::hsla(0.0, 0.0, 1.0, alpha);
    div()
        .id("livery-address")
        .tooltip(super::kit::keyed_tip(status.says(), None::<&str>))
        .absolute()
        .top(px(14.0))
        .right(px(18.0))
        .flex()
        .items_center()
        .gap(px(8.0))
        .pl(px(11.0))
        .pr(px(9.0))
        .py(px(3.0))
        .rounded_full()
        .bg(gpui::Hsla::from(gpui::Rgba {
            r: 10.0 / 255.0,
            g: 14.0 / 255.0,
            b: 24.0 / 255.0,
            a: 0.66,
        }))
        .border_1()
        .border_color(white(0.16))
        .text_size(px(10.0))
        .line_height(px(15.5))
        .text_color(white(0.94))
        .child(super::livery::status_mark(status))
        .child(format!("mumble://{}:{}", server.host, server.port))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn saved(id: &str, host: &str, port: u16, favorite: bool) -> SavedServer {
        SavedServer {
            id: id.to_owned().into(),
            label: host.to_owned().into(),
            host: host.to_owned().into(),
            port,
            username: "Alex".into(),
            certificate: None,
            favorite,
        }
    }

    #[test]
    fn identities_of_one_address_are_one_server() {
        let servers = [
            saved("a", "one.example", 64738, false),
            saved("b", "two.example", 64738, false),
            saved("c", "one.example", 64738, true),
            saved("d", "one.example", 1234, false),
        ];
        let groups = group(&servers);
        let keys: Vec<_> = groups.iter().map(|group| group.key.as_str()).collect();
        assert_eq!(
            keys,
            ["one.example:64738", "two.example:64738", "one.example:1234"]
        );
        assert_eq!(groups[0].identities.len(), 2);
        assert!(
            groups[0].favorite,
            "a favourite identity makes the server one"
        );
        assert!(!groups[2].favorite, "another port is another server");
    }
}
