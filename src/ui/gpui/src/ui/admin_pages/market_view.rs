//! The Marketplace page as it is drawn: the search with the way to ask
//! again, what stands in the way of installing, and a card for each plugin
//! found, with its icon, what it is, and the way to install it.

use gpui::{
    AnyElement, Context, Hsla, IntoElement, ParentElement, SharedString, Styled, div,
    linear_color_stop, linear_gradient, prelude::*, px,
};

use super::super::Shell;
use super::super::kit::{
    Banner, Button, Card, Emphasis, Note, PageTitle, SearchField, Select, Size, icon,
};
use super::market::{Market, Shown, incompatible_words};
use super::server_parts::{accent_pill, empty, pill, scrolled};
use crate::marketplace::{self, Plugin};
use crate::theme::Theme;
use crate::ui::widgets::EMPHASIS;
use crate::words::t;

/// The marketplaces a developer may choose between, as the web UI offers
/// them.
const DEV_BASES: [(&str, &str); 2] = [
    ("Production", marketplace::PROD_BASE),
    ("Local (localhost)", marketplace::LOCAL_BASE),
];

/// The page: the list, or the plugin whose own page is open.
pub(super) fn render(
    market: &Market,
    can_install: bool,
    developer: bool,
    theme: &Theme,
    cx: &mut Context<Shell>,
) -> AnyElement {
    if let Some(detail) = market.detail.as_ref() {
        return super::market_detail_view::render(market, detail, can_install, theme, cx);
    }
    div()
        .id("admin-marketplace-page")
        .flex_1()
        .min_h_0()
        .flex()
        .flex_col()
        .child(
            PageTitle::new(t!("Plugin Marketplace"))
                .below(20.0)
                .action(toolbar(market, developer, cx)),
        )
        .child(scrolled(
            "marketplace-body",
            div().children(banners(market, can_install)).child(results(
                market,
                can_install,
                theme,
                cx,
            )),
        ))
        .into_any_element()
}

/// The search, the marketplace chosen where a developer may choose, and
/// the way to ask again.
fn toolbar(market: &Market, developer: bool, cx: &mut Context<Shell>) -> impl IntoElement + use<> {
    let refresh = Button::new("marketplace-refresh", t!("Refresh"))
        .emphasis(Emphasis::Outlined)
        .size(Size::Compact)
        .start_icon("refresh-cw")
        .disabled(market.loading)
        .on_click(cx.listener(|shell, _, _, cx| shell.search_market(cx)));
    let chosen = DEV_BASES
        .iter()
        .position(|(_, base)| *base == market.base)
        .unwrap_or_default();
    div()
        .flex()
        .items_center()
        .gap(px(6.0))
        .child(SearchField::new(market.search.clone()).width(220.0))
        .when(developer, |bar| {
            bar.child(
                div().w(px(180.0)).child(
                    Select::new(
                        "marketplace-base",
                        DEV_BASES
                            .iter()
                            .map(|(name, _)| SharedString::new_static(name))
                            .collect(),
                        chosen,
                    )
                    .on_choose(cx.listener(|shell, at: &usize, _, cx| {
                        if let Some((_, base)) = DEV_BASES.get(*at) {
                            shell.choose_market_base(base, cx);
                        }
                    })),
                ),
            )
        })
        .child(refresh)
}

/// What stands in the way, and how the last install went.
fn banners(market: &Market, can_install: bool) -> Vec<AnyElement> {
    let mut said = Vec::new();
    let mut say = |id: &'static str, note: Note, words: SharedString| {
        said.push(
            div()
                .debug_selector(move || id.to_owned())
                .child(Banner::new(note).child(words))
                .into_any_element(),
        );
    };
    if let Some(error) = market.error.clone() {
        say("marketplace-error", Note::Danger, error);
    }
    if !can_install {
        say(
            "marketplace-unsupported",
            Note::Warn,
            t!("Installing plugins requires Fancy Mumble server version 0.4.0 or later."),
        );
    }
    if let Some(ack) = market.ack.as_ref() {
        said.push(ack_banner("marketplace-ack", ack));
    }
    said
}

/// How an install went, said as the web UI says it.
pub(super) fn ack_banner(id: &'static str, ack: &crate::engine::PluginAck) -> AnyElement {
    let banner = if ack.ok {
        Banner::new(Note::Ok).child(t!(
            "Installed {{name}}",
            name = ack.plugin_name.clone().unwrap_or_default()
        ))
    } else {
        Banner::new(Note::Danger).child(format!(
            "{}: {}",
            t!("Install failed"),
            ack.error.clone().unwrap_or_default()
        ))
    };
    div()
        .debug_selector(move || id.to_owned())
        .child(banner)
        .into_any_element()
}

/// The cards, or what the page says while there are none.
fn results(
    market: &Market,
    can_install: bool,
    theme: &Theme,
    cx: &mut Context<Shell>,
) -> AnyElement {
    if market.results.is_empty() {
        return div()
            .mt(px(12.0))
            .child(if market.loading {
                empty(
                    "marketplace-empty",
                    None,
                    t!("Loading marketplace..."),
                    theme,
                )
            } else {
                empty(
                    "marketplace-empty",
                    Some("store"),
                    t!("No plugins match your search."),
                    theme,
                )
            })
            .into_any_element();
    }
    // As the web UI's grid of columns at least 300 wide: a row fills with
    // as many as fit.
    div()
        .mt(px(12.0))
        .flex()
        .flex_wrap()
        .gap(px(12.0))
        .children(
            market
                .results
                .iter()
                .enumerate()
                .map(|(at, plugin)| card(at, plugin, market, can_install, theme, cx)),
        )
        .into_any_element()
}

/// The square that stands for a plugin: its icon, or its initial on its
/// colours.
pub(super) fn plugin_icon(
    plugin: &Plugin,
    market: &Market,
    side: f32,
    rounded: gpui::Pixels,
) -> AnyElement {
    let url = marketplace::picture_url(plugin.icon_url.as_deref(), &market.base);
    let base = div()
        .flex_none()
        .size(px(side))
        .rounded(rounded)
        .overflow_hidden();
    if let Some(Shown::Got(picture)) = market.picture(url.as_ref()) {
        return base
            .child(
                gpui::img(std::sync::Arc::clone(picture))
                    .size_full()
                    .object_fit(gpui::ObjectFit::Cover),
            )
            .into_any_element();
    }
    let (from, to) = marketplace::banner_colours(plugin.seed());
    base.bg(slant(from, to))
        .flex()
        .items_center()
        .justify_center()
        .text_size(px(side * 0.42))
        .font_weight(gpui::FontWeight::BOLD)
        .text_color(gpui::white())
        .child(plugin.initial())
        .into_any_element()
}

/// The web store's slant from `from` to `to`, top left to bottom right.
pub(super) fn slant(from: Hsla, to: Hsla) -> gpui::Background {
    linear_gradient(
        135.0,
        linear_color_stop(from, 0.0),
        linear_color_stop(to, 1.0),
    )
}

/// One plugin found.
fn card(
    at: usize,
    plugin: &Plugin,
    market: &Market,
    can_install: bool,
    theme: &Theme,
    cx: &mut Context<Shell>,
) -> AnyElement {
    let incompatible = plugin.incompatible();
    div()
        .id(("market-plugin", at))
        .debug_selector(move || format!("market-plugin-{at}"))
        .flex_1()
        .flex_basis(px(300.0))
        .min_w(px(300.0))
        .child(
            Card::new()
                .h_full()
                .child(
                    div()
                        .flex()
                        .items_start()
                        .gap(px(10.0))
                        .child(plugin_icon(plugin, market, 38.0, theme.skin.radius_md))
                        .child(heading(at, plugin, market, theme, cx)),
                )
                .when_some(plugin.description.clone(), |card, about| {
                    card.child(
                        div()
                            .mt(px(9.0))
                            .text_size(px(11.5))
                            .line_height(gpui::relative(1.55))
                            .text_color(theme.c.muted)
                            .child(about),
                    )
                })
                .when(!plugin.capabilities.is_empty(), |card| {
                    card.child(
                        div().mt(px(9.0)).flex().flex_wrap().gap(px(4.0)).children(
                            plugin
                                .capabilities
                                .iter()
                                .map(|capability| pill(capability.clone(), 10.0, theme)),
                        ),
                    )
                })
                .when(incompatible, |card| {
                    card.child(Banner::new(Note::Warn).child(incompatible_words()))
                })
                .child(install_row(at, plugin, market, can_install, theme, cx)),
        )
        .into_any_element()
}

/// Its name, which opens its own page, and what is known of it.
fn heading(
    at: usize,
    plugin: &Plugin,
    market: &Market,
    theme: &Theme,
    cx: &mut Context<Shell>,
) -> impl IntoElement + use<> {
    let id = plugin.id.clone();
    div()
        .flex_1()
        .min_w_0()
        .child(
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .gap(px(6.0))
                .child(
                    div()
                        .id(("market-plugin-name", at))
                        .debug_selector(move || format!("market-plugin-name-{at}"))
                        .cursor_pointer()
                        .text_size(px(13.0))
                        .font_weight(EMPHASIS)
                        .hover(gpui::Styled::underline)
                        .child(SharedString::from(plugin.name.clone()))
                        .on_click(cx.listener(move |shell, _, _, cx| {
                            shell.open_market_plugin(id.clone(), cx);
                        })),
                )
                .when(plugin.official, |line| {
                    line.child(accent_pill(t!("Official"), 9.5, theme))
                }),
        )
        .child(
            div()
                .mt(px(3.0))
                .flex()
                .flex_wrap()
                .items_center()
                .gap(px(8.0))
                .text_size(px(10.5))
                .text_color(theme.c.muted)
                .children(facts(plugin, market.installed(&plugin.id), false, theme)),
        )
}

/// The facts under a plugin's name: its version, whether it is installed,
/// its plugin interface, its author, its stars, and on its own page its
/// downloads and licence.
pub(super) fn facts(
    plugin: &Plugin,
    installed: bool,
    own_page: bool,
    theme: &Theme,
) -> Vec<AnyElement> {
    let mut facts = vec![
        div()
            .child(format!("v{}", plugin.version))
            .into_any_element(),
    ];
    if installed && !own_page {
        facts.push(
            div()
                .flex()
                .items_center()
                .gap(px(2.0))
                .child(icon("check", 10.0, theme.c.muted))
                .child(t!("Installed"))
                .into_any_element(),
        );
    }
    if let Some(abi) = plugin.abi_version {
        facts.push(
            div()
                .when(plugin.incompatible(), |fact| fact.text_color(theme.c.bad))
                .child(t!("API v{{version}}", version = abi))
                .into_any_element(),
        );
    }
    if let Some(author) = plugin.author.clone() {
        facts.push(
            div()
                .child(t!("by {{author}}", author = author))
                .into_any_element(),
        );
    }
    if let Some(rating) = plugin.rating {
        facts.push(
            div()
                .flex()
                .items_center()
                .gap(px(2.0))
                .child(icon("star", 11.0, theme.c.muted))
                .child(format!("{rating:.1}"))
                .into_any_element(),
        );
    }
    if own_page {
        if let Some(count) = plugin.downloads {
            facts.push(
                div()
                    .child(t!("{{count}} downloads", count = count))
                    .into_any_element(),
            );
        }
        if let Some(license) = plugin.license.clone() {
            facts.push(div().child(license).into_any_element());
        }
    }
    facts
}

/// The way to install it, and how often it was downloaded.
fn install_row(
    at: usize,
    plugin: &Plugin,
    market: &Market,
    can_install: bool,
    theme: &Theme,
    cx: &mut Context<Shell>,
) -> impl IntoElement + use<> {
    let installed = market.installed(&plugin.id);
    let installing = market.installing.as_deref() == Some(plugin.id.as_str());
    let words = if installing {
        t!("Installing...")
    } else if installed {
        t!("Installed")
    } else {
        t!("Install")
    };
    let id = plugin.id.clone();
    let button = Button::new("market-install", words)
        .selector(format!("market-install-{at}"))
        .size(Size::Compact)
        .start_icon(if installed { "check" } else { "download" })
        .emphasis(if installed {
            Emphasis::Outlined
        } else {
            Emphasis::Contained
        })
        .disabled(installing || !can_install || plugin.incompatible() || installed)
        .on_click(cx.listener(move |shell, _, _, cx| shell.install_market_plugin(&id, cx)));
    div()
        .mt(px(12.0))
        .flex()
        .items_center()
        .gap(px(10.0))
        .child(button)
        .when_some(plugin.downloads, |row, count| {
            row.child(
                div()
                    .text_size(px(10.5))
                    .text_color(theme.c.dim)
                    .child(t!("{{count}} downloads", count = count)),
            )
        })
}
